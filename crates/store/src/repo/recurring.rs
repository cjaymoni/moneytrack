//! Repeating rows: a series, like rent or salary, and the planned rows it writes ahead.
//!
//! A series writes real planned rows rather than being projected at read time, so the
//! ledger, the forecast and budgets see them without knowing series exist. The rows are
//! kept between [`TOP_UP_BELOW_DAYS`] and [`AHEAD_DAYS`] ahead: [`Store::top_up`] writes the
//! next stretch for any series that has fallen below the first, through to the second, so
//! every device that holds the ledger keeps the same year ahead.

use mt_core::enums::{Direction, RecurrenceFreq, TxStatus};
use mt_core::ids::{AccountId, CategoryId, RecurringId, TxId};
use mt_core::model::{RecurringRule, SyncMeta};
use mt_core::money::Money;
use mt_core::recurrence;
use mt_core::zone::series_zone;
use time::{Date, Duration};
use uuid::Uuid;

use crate::change::Table;
use crate::error::StoreError;
use crate::open::Store;
use crate::repo::{accounts, categories, transactions};
use crate::sql::{self, Reader};

/// The table, for error messages.
const ENTITY: &str = "repeating";

/// How far ahead a series' rows are written: a year and a day.
pub const AHEAD_DAYS: i64 = 366;

/// A series with rows written less than this far ahead is topped up. Above the longest
/// forecast (180 days), so a forecast never runs past the rows a series has written.
pub const TOP_UP_BELOW_DAYS: i64 = 190;

/// How far back a series may start: a year. Further back is history, better added a row
/// at a time than generated as a backlog of overdue payments.
pub const EARLIEST_START_DAYS: i64 = 366;

/// The longest a series' name is kept to; the label itself may be longer.
const NAME_CHARS: usize = 64;

/// The most periods a series may skip between rows.
pub const MOST_INTERVAL: u16 = 99;

/// What one top-up did: how many rows it wrote, and each series that would not top up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopUp {
    /// Rows written across every series that topped up.
    pub written: usize,
    /// Each series that failed, and why. The others topped up regardless.
    pub failed: Vec<(RecurringId, String)>,
}

/// What a caller supplies to start a series.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRecurring {
    /// The account its rows land in.
    pub account_id: AccountId,
    /// Money in or out.
    pub direction: Direction,
    /// Each row's amount, in the account's currency.
    pub amount: Money,
    /// The category each row is filed under.
    pub category_id: Option<CategoryId>,
    /// Each row's label.
    pub label: String,
    /// Each row's counterparty.
    pub counterparty: Option<String>,
    /// Daily, weekly, monthly or yearly.
    pub freq: RecurrenceFreq,
    /// Every `interval` of them.
    pub interval: u16,
    /// The first date; the day of the week or month it falls on is the one it keeps.
    pub starts_on: Date,
    /// The last date it may fall on, if it ends.
    pub ends_on: Option<Date>,
    /// The zone its dates are reckoned in, as `mt_core::zone::series_zone_name` spells it:
    /// `Africa/Accra` or a fixed offset like `UTC+01:00`.
    pub timezone: String,
}

impl Store {
    /// Starts a series, writes its planned rows for the year ahead, and returns it.
    ///
    /// A first date in the past (up to a year back) writes the dates already gone as planned
    /// rows too, for the person to mark as paid.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for an account or category that does not exist,
    /// [`StoreError::Invalid`] for an amount of nothing or in another currency, a category
    /// of the other kind, a first date more than a year back, or a series the model refuses;
    /// [`StoreError::Rule`] if its dates cannot be generated; or [`StoreError::Database`].
    pub fn create_recurring(
        &self,
        new: &NewRecurring,
        today: Date,
    ) -> Result<RecurringRule, StoreError> {
        if !(1..=MOST_INTERVAL).contains(&new.interval) {
            return Err(invalid(&format!(
                "expected every 1 to {MOST_INTERVAL} periods"
            )));
        }
        if series_zone(&new.timezone).is_none() {
            return Err(invalid(&format!(
                "{} is not a zone a series can be reckoned in",
                new.timezone
            )));
        }
        if new.amount.minor() <= 0 {
            return Err(invalid("the amount must be more than nothing"));
        }
        if new.starts_on < today - Duration::days(EARLIEST_START_DAYS) {
            return Err(invalid(
                "it starts more than a year ago; add past payments one at a time instead",
            ));
        }
        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let label = new.label.trim().to_owned();
        let rule = RecurringRule {
            id: RecurringId::from(Uuid::now_v7()),
            name: label
                .chars()
                .take(NAME_CHARS)
                .collect::<String>()
                .trim()
                .to_owned(),
            account_id: new.account_id,
            direction: new.direction,
            amount: new.amount,
            category_id: new.category_id,
            label,
            counterparty: new
                .counterparty
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned),
            freq: new.freq,
            interval: new.interval,
            by_month_day: match new.freq {
                RecurrenceFreq::Monthly | RecurrenceFreq::Yearly => Some(new.starts_on.day()),
                RecurrenceFreq::Daily | RecurrenceFreq::Weekly => None,
            },
            by_weekday: match new.freq {
                RecurrenceFreq::Weekly => Some(new.starts_on.weekday().number_days_from_monday()),
                _ => None,
            },
            starts_on: new.starts_on,
            ends_on: new.ends_on,
            generated_through: None,
            timezone: new.timezone.clone(),
            sync: SyncMeta {
                created_at: now,
                updated_at: now,
                deleted_at: None,
                device_id: self.device_id(),
            },
        };
        rule.validate()
            .map_err(|reason| StoreError::invalid(ENTITY, &reason))?;

        let mut connection = self.connection()?;
        let account = accounts::one(&connection, rule.account_id)?;
        if rule.amount.currency() != account.currency {
            return Err(invalid(&format!(
                "the amount is in {} and the account holds {}",
                rule.amount.currency().code(),
                account.currency.code()
            )));
        }
        if let Some(category) = rule.category_id {
            categories::require(&connection, category, rule.direction)?;
        }
        // The series and its first year of rows go in together, or neither does.
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin a series", &error))?;
        insert(&transaction, &rule)?;
        generate_ahead(&transaction, &rule, today, now)?;
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit a series", &error))?;
        let written = one(&connection, rule.id)?;
        drop(connection);
        self.published(&[Table::Recurring, Table::Transactions])?;
        Ok(written)
    }

    /// Writes the next stretch of rows for every series that has fallen below
    /// [`TOP_UP_BELOW_DAYS`] ahead, through to [`AHEAD_DAYS`]. Safe to run as often as you
    /// like: a series already written that far is left alone.
    ///
    /// Each series tops up in its own transaction, its rows and watermark together, so one
    /// that will not generate — too many rows after a long gap, a zone no client writes —
    /// is reported in [`TopUp::failed`] while every other series still gets its rows.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the series cannot be listed.
    pub fn top_up(&self, today: Date) -> Result<TopUp, StoreError> {
        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let below = today + Duration::days(TOP_UP_BELOW_DAYS);
        let mut connection = self.connection()?;
        let due: Vec<RecurringRule> = all(&connection)?
            .into_iter()
            .filter(|rule| needs_top_up(rule, below))
            .collect();
        let mut result = TopUp {
            written: 0,
            failed: Vec::new(),
        };
        for rule in &due {
            match top_up_one(&mut connection, rule, today, now) {
                Ok(written) => result.written += written,
                Err(error) => result.failed.push((rule.id, error.to_string())),
            }
        }
        drop(connection);
        if result.written > 0 {
            self.published(&[Table::Recurring, Table::Transactions])?;
        }
        Ok(result)
    }

    /// Stops a series: it writes no more, and its planned rows still to come are removed.
    /// Rows that happened stay, and so do planned ones already due, for the person to mark
    /// as paid or delete. Returns how many rows were removed.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a series that does not exist, or [`StoreError::Database`].
    pub fn stop_recurring(&self, id: RecurringId) -> Result<usize, StoreError> {
        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let mut connection = self.connection()?;
        let rule = one(&connection, id)?;
        let stamped = sql::millis_from_instant(ENTITY, now.max(rule.sync.updated_at))?;
        let device = self.device_id().to_string();
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin stopping a series", &error))?;
        transaction
            .execute(
                "UPDATE recurring SET deleted_at = ?2, updated_at = max(updated_at + 1, ?2), device_id = ?3, dirty = 1
                 WHERE id = ?1 AND deleted_at IS NULL",
                rusqlite::params![id.to_string(), stamped, device],
            )
            .map_err(|error| StoreError::database("stop a series", &error))?;
        // `max(created_at, ...)` keeps a row's timeline whole if the clock was stepped back.
        let removed = transaction
            .execute(
                "UPDATE transactions
                 SET deleted_at = max(created_at, ?2), updated_at = max(updated_at + 1, ?2),
                     device_id = ?3, dirty = 1
                 WHERE recurring_id = ?1 AND deleted_at IS NULL
                   AND status = 'pending' AND booked_at > ?2",
                rusqlite::params![id.to_string(), stamped, device],
            )
            .map_err(|error| StoreError::database("remove a series' planned rows", &error))?;
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit stopping a series", &error))?;
        drop(connection);
        self.published(&[Table::Recurring, Table::Transactions])?;
        Ok(removed)
    }

    /// Every live series, oldest first.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the query fails, or [`StoreError::UnreadableRow`].
    pub fn recurring_rules(&self) -> Result<Vec<RecurringRule>, StoreError> {
        all(&*self.connection()?)
    }
}

fn invalid(reason: &str) -> StoreError {
    StoreError::Invalid {
        entity: ENTITY,
        reason: reason.to_owned(),
    }
}

/// Tops up one series in a transaction of its own.
fn top_up_one(
    connection: &mut rusqlite::Connection,
    rule: &RecurringRule,
    today: Date,
    now: time::OffsetDateTime,
) -> Result<usize, StoreError> {
    let transaction = connection
        .transaction()
        .map_err(|error| StoreError::database("begin a top-up", &error))?;
    let written = generate_ahead(&transaction, rule, today, now)?;
    transaction
        .commit()
        .map_err(|error| StoreError::database("commit a top-up", &error))?;
    Ok(written)
}

/// Whether a series has fallen below the line and still has dates to write.
fn needs_top_up(rule: &RecurringRule, below: Date) -> bool {
    match rule.generated_through {
        None => true,
        Some(done) => done < below && rule.ends_on.is_none_or(|end| done < end),
    }
}

/// Generates one series' rows through [`AHEAD_DAYS`] from `today` and writes them with its
/// new watermark, inside the caller's transaction. Returns how many rows were written.
fn generate_ahead(
    connection: &rusqlite::Connection,
    rule: &RecurringRule,
    today: Date,
    now: time::OffsetDateTime,
) -> Result<usize, StoreError> {
    // Reckoned in the series' own stored zone, not wherever the phone is now, so a series
    // lands on the same days on every device.
    let zone = series_zone(&rule.timezone).ok_or_else(|| StoreError::Rule {
        rule: "repeating",
        reason: format!(
            "{} is not a zone a series can be reckoned in",
            rule.timezone
        ),
    })?;
    let through = today + Duration::days(AHEAD_DAYS);
    let generation = recurrence::generate(rule, through, now, zone, || TxId::from(Uuid::now_v7()))
        .map_err(|reason| StoreError::Rule {
            rule: "repeating",
            reason: reason.to_string(),
        })?;
    let mut written = 0;
    for row in &generation.rows {
        debug_assert_eq!(row.status, TxStatus::Pending);
        if transactions::insert_generated(connection, row)? {
            written += 1;
        }
    }
    // Not stamped and not marked unsent, on purpose: how far this device has written a
    // series' planned rows is its own progress, not an edit of the series. Each device tops
    // up a series itself, and phase C gives a planned row an id from its series and date,
    // so two devices write the same row rather than two (docs/PLAN.md, Sync).
    connection
        .execute(
            "UPDATE recurring SET generated_through = ?2 WHERE id = ?1",
            rusqlite::params![
                rule.id.to_string(),
                sql::date_text(ENTITY, generation.generated_through)?
            ],
        )
        .map_err(|error| StoreError::database("move a series' watermark", &error))?;
    Ok(written)
}

/// Writes one series row.
fn insert(connection: &rusqlite::Connection, rule: &RecurringRule) -> Result<(), StoreError> {
    let stamped = sql::millis_from_instant(ENTITY, rule.sync.created_at)?;
    connection
        .execute(
            "INSERT INTO recurring (
                 id, name, account_id, direction, amount_minor, currency, category_id, label,
                 counterparty, freq, interval, by_month_day, by_weekday, starts_on, ends_on,
                 generated_through, timezone, created_at, updated_at, deleted_at, device_id
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                       NULL, ?16, ?17, ?17, NULL, ?18)",
            rusqlite::params![
                rule.id.to_string(),
                rule.name,
                rule.account_id.to_string(),
                rule.direction.as_str(),
                rule.amount.minor(),
                rule.amount.currency().code(),
                rule.category_id.map(|id| id.to_string()),
                rule.label,
                rule.counterparty,
                rule.freq.as_str(),
                rule.interval,
                rule.by_month_day,
                rule.by_weekday,
                sql::date_text(ENTITY, rule.starts_on)?,
                rule.ends_on
                    .map(|day| sql::date_text(ENTITY, day))
                    .transpose()?,
                rule.timezone,
                stamped,
                rule.sync.device_id.to_string(),
            ],
        )
        .map_err(|error| StoreError::database("insert a series", &error))?;
    Ok(())
}

/// Every live series, oldest first, on a connection the caller already holds.
fn all(connection: &rusqlite::Connection) -> Result<Vec<RecurringRule>, StoreError> {
    let mut statement = connection
        .prepare("SELECT * FROM recurring WHERE deleted_at IS NULL ORDER BY created_at, id")
        .map_err(|error| StoreError::database("prepare the series list", &error))?;
    let rows = statement
        .query_map([], |row| Ok(read(row)))
        .map_err(|error| StoreError::database("list series", &error))?;
    let mut rules = Vec::new();
    for row in rows {
        rules.push(row.map_err(|error| StoreError::database("read a series", &error))??);
    }
    Ok(rules)
}

/// One live series.
fn one(connection: &rusqlite::Connection, id: RecurringId) -> Result<RecurringRule, StoreError> {
    let found = connection.query_row(
        "SELECT * FROM recurring WHERE id = ?1 AND deleted_at IS NULL",
        [id.to_string()],
        |row| Ok(read(row)),
    );
    match found {
        Ok(rule) => rule,
        Err(rusqlite::Error::QueryReturnedNoRows) => Err(StoreError::NotFound {
            entity: ENTITY,
            id: id.to_string(),
        }),
        Err(error) => Err(StoreError::database("read a series", &error)),
    }
}

/// Reads one row.
pub(crate) fn read(row: &rusqlite::Row<'_>) -> Result<RecurringRule, StoreError> {
    let reader = Reader::new(ENTITY, row)?;
    let currency = reader.currency("currency")?;
    Ok(RecurringRule {
        id: reader.id("id")?,
        name: reader.text("name")?,
        account_id: reader.id("account_id")?,
        direction: reader.variant("direction")?,
        amount: reader.money("amount_minor", currency)?,
        category_id: reader.optional_id("category_id")?,
        label: reader.text("label")?,
        counterparty: reader.optional_text("counterparty")?,
        freq: reader.variant("freq")?,
        interval: reader.narrowed("interval")?,
        by_month_day: reader.optional_narrowed("by_month_day")?,
        by_weekday: reader.optional_narrowed("by_weekday")?,
        starts_on: reader.date("starts_on")?,
        ends_on: reader.optional_date("ends_on")?,
        generated_through: reader.optional_date("generated_through")?,
        timezone: reader.text("timezone")?,
        sync: SyncMeta {
            created_at: reader.instant("created_at")?,
            updated_at: reader.instant("updated_at")?,
            deleted_at: reader.optional_instant("deleted_at")?,
            device_id: reader.id("device_id")?,
        },
    })
}
