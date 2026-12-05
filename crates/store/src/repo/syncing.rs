//! Rows in and out for the sync: what this device has not sent yet, marking it sent, and
//! applying what another device sent.
//!
//! Which copy of a row wins is `mt_sync::version::decide`; this module only reads the local
//! side of that question and writes the answer. A row written from another device is
//! written whole, with that device's stamp and device id, and is not marked unsent: it came
//! from elsewhere and is not this device's to pass on.

use std::collections::{HashMap, HashSet};

use mt_core::ids::DeviceId;
use mt_core::model::{Account, Budget, Category, CategoryRule, RecurringRule, Transaction};
use mt_sync::row::Row;
use mt_sync::version::{Decision, Local, Version, decide};
use rusqlite::{Connection, OptionalExtension};
use uuid::Uuid;

use crate::change::Table;
use crate::error::StoreError;
use crate::open::Store;
use crate::repo::{accounts, budgets, categories, recurring, suggest, transactions};
use crate::sql::{self, Reader};

/// For error messages about the sync columns themselves.
const ENTITY: &str = "synced row";

/// What applying a batch of rows from another device did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// Rows this device did not have, now written.
    pub inserted: usize,
    /// Rows this device had an older copy of, now replaced.
    pub replaced: usize,
    /// Rows this device has a newer copy of, left as they are.
    pub kept: usize,
    /// Rows this device already had at exactly this write.
    pub same: usize,
    /// Rows where a change made on this device, not yet sent, lost to a newer one from
    /// elsewhere. Only reported: whether to show it is still open (`docs/PLAN.md`).
    pub overwritten: Vec<Overwritten>,
}

/// A row whose unsent local change was replaced by a newer one from another device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overwritten {
    /// The table it is in.
    pub table: Table,
    /// Its id.
    pub id: Uuid,
}

/// The tables the sync carries, parents before the rows that point at them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Synced {
    Accounts,
    Categories,
    Recurring,
    Transactions,
    CategoryRules,
    Budgets,
}

impl Synced {
    /// Every synced table, in an order where a row's references come before it: a series
    /// points at an account and a category, a row at its series, a rule and a budget at
    /// their category.
    const IN_ORDER: [Self; 6] = [
        Self::Accounts,
        Self::Categories,
        Self::Recurring,
        Self::Transactions,
        Self::CategoryRules,
        Self::Budgets,
    ];

    const fn of(row: &Row) -> Self {
        match row {
            Row::Account(_) => Self::Accounts,
            Row::Category(_) => Self::Categories,
            Row::Recurring(_) => Self::Recurring,
            Row::Transaction(_) => Self::Transactions,
            Row::CategoryRule(_) => Self::CategoryRules,
            Row::Budget(_) => Self::Budgets,
        }
    }

    /// The table's name in SQL. A fixed spelling, never from input.
    const fn name(self) -> &'static str {
        match self {
            Self::Accounts => "accounts",
            Self::Categories => "categories",
            Self::Recurring => "recurring",
            Self::Transactions => "transactions",
            Self::CategoryRules => "category_rules",
            Self::Budgets => "budgets",
        }
    }

    /// The table, for the change bus and for callers.
    const fn table(self) -> Table {
        match self {
            Self::Accounts => Table::Accounts,
            Self::Categories => Table::Categories,
            Self::Recurring => Table::Recurring,
            Self::Transactions => Table::Transactions,
            Self::CategoryRules => Table::CategoryRules,
            Self::Budgets => Table::Budgets,
        }
    }

    /// What one row is called in error messages.
    const fn entity(self) -> &'static str {
        match self {
            Self::Accounts => "account",
            Self::Categories => "category",
            Self::Recurring => "series",
            Self::Transactions => "transaction",
            Self::CategoryRules => "category rule",
            Self::Budgets => "budget",
        }
    }

    /// The order unsent rows are read in. A category's parent goes before it, so a batch
    /// cut short never sends a subcategory ahead of the category it sits in.
    const fn sending_order(self) -> &'static str {
        match self {
            Self::Categories => "parent_id IS NOT NULL, created_at, id",
            _ => "created_at, id",
        }
    }

    /// Reads one stored row of this table as a row to send.
    fn read(self, row: &rusqlite::Row<'_>) -> Result<Row, StoreError> {
        Ok(match self {
            Self::Accounts => Row::Account(accounts::read(row)?),
            Self::Categories => Row::Category(categories::read(row)?),
            Self::Recurring => Row::Recurring(RecurringRule {
                // This device's progress through the series, not part of the row.
                generated_through: None,
                ..recurring::read(row)?
            }),
            Self::Transactions => Row::Transaction(transactions::read(row)?),
            Self::CategoryRules => Row::CategoryRule(suggest::read_rule(row)?),
            Self::Budgets => Row::Budget(budgets::read(row)?),
        })
    }
}

impl Store {
    /// Up to `most` rows changed on this device and not yet sent, parents first: every
    /// account before any category, every category before any series, and so on. Deleted
    /// rows are included, since a deletion is a change the other devices need.
    ///
    /// The batch stays unsent until [`Store::mark_sent`] is called with it, so a send that
    /// fails is simply read again next time.
    ///
    /// # Errors
    /// [`StoreError::Database`] if a query fails, or [`StoreError::UnreadableRow`].
    pub fn unsent(&self, most: usize) -> Result<Vec<Row>, StoreError> {
        let connection = self.connection()?;
        let mut rows = Vec::new();
        for synced in Synced::IN_ORDER {
            let room = most.saturating_sub(rows.len());
            if room == 0 {
                break;
            }
            rows.extend(unsent_in(&connection, synced, room)?);
        }
        Ok(rows)
    }

    /// Marks rows as sent, returning how many were.
    ///
    /// A row is marked only if it is still at the write that was sent. One edited again
    /// since it was read out stays unsent, so that edit goes out next time rather than
    /// being lost behind the copy already sent.
    ///
    /// # Errors
    /// [`StoreError::Invalid`] for a stamp outside the years the schema allows, or
    /// [`StoreError::Database`].
    pub fn mark_sent(&self, sent: &[Row]) -> Result<usize, StoreError> {
        let mut by_table: HashMap<Synced, Vec<serde_json::Value>> = HashMap::new();
        for row in sent {
            let version = row.version();
            by_table
                .entry(Synced::of(row))
                .or_default()
                .push(serde_json::json!([
                    row.id().to_string(),
                    sql::millis_from_instant(ENTITY, version.updated_at())?,
                    version.device_id().to_string(),
                ]));
        }
        if by_table.is_empty() {
            return Ok(0);
        }
        let mut connection = self.connection()?;
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin marking rows sent", &error))?;
        let mut marked = 0;
        for synced in Synced::IN_ORDER {
            let Some(versions) = by_table.remove(&synced) else {
                continue;
            };
            // One statement per table, the sent versions passed as one JSON parameter.
            marked += transaction
                .execute(
                    &format!(
                        "UPDATE {} SET dirty = 0
                         WHERE dirty = 1 AND (id, updated_at, device_id) IN (
                             SELECT value ->> 0, value ->> 1, value ->> 2 FROM json_each(?1))",
                        synced.name()
                    ),
                    [serde_json::Value::Array(versions).to_string()],
                )
                .map_err(|error| {
                    StoreError::database(format!("mark {} rows sent", synced.name()), &error)
                })?;
        }
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit marking rows sent", &error))?;
        Ok(marked)
    }

    /// Applies rows sent by another device, all or none.
    ///
    /// Each row is settled against this device's copy by [`decide`]: written if it is new
    /// here or newer than the copy here, left alone otherwise. Rows within the batch may
    /// come in any order; references between them are checked once the whole batch is
    /// written. A row that appears twice is settled twice, so the newer copy wins whichever
    /// comes first.
    ///
    /// A series keeps this device's own progress through it (`generated_through`): a new
    /// series starts with none, and a replaced one keeps what it had.
    ///
    /// # Errors
    /// [`StoreError::Invalid`] for a row the model refuses, or one pointing at a row this
    /// device does not have and the batch does not bring; [`StoreError::Database`] for a
    /// write the schema refuses, such as a second row for one bank reference. Nothing is
    /// written on any error.
    pub fn apply_incoming(&self, rows: &[Row]) -> Result<Applied, StoreError> {
        for row in rows {
            row.validate().map_err(|reason| StoreError::Invalid {
                entity: Synced::of(row).entity(),
                reason: format!("{} from another device: {reason}", row.id()),
            })?;
        }
        if rows.is_empty() {
            return Ok(Applied::default());
        }

        let mut connection = self.connection()?;
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin applying rows", &error))?;
        // Checked at commit instead of per statement, so a batch may carry a row before the
        // row it points at. Reset by SQLite when the transaction ends.
        transaction
            .execute_batch("PRAGMA defer_foreign_keys = ON;")
            .map_err(|error| StoreError::database("defer reference checks", &error))?;

        let mut held = local_versions(&transaction, rows)?;
        let mut applied = Applied::default();
        let mut written: HashSet<Synced> = HashSet::new();
        for row in rows {
            let synced = Synced::of(row);
            let key = (synced, row.id());
            let arrived = row.version();
            match decide(held.get(&key).copied(), arrived) {
                Decision::Insert => applied.inserted += 1,
                Decision::Replace { overwrites_unsent } => {
                    applied.replaced += 1;
                    if overwrites_unsent {
                        applied.overwritten.push(Overwritten {
                            table: synced.table(),
                            id: row.id(),
                        });
                    }
                }
                Decision::Keep => {
                    applied.kept += 1;
                    continue;
                }
                Decision::Same => {
                    applied.same += 1;
                    continue;
                }
            }
            write(&transaction, row)?;
            written.insert(synced);
            held.insert(
                key,
                Local {
                    version: arrived,
                    is_unsent: false,
                },
            );
        }

        refuse_dangling(&transaction)?;
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit rows from another device", &error))?;
        drop(connection);
        let tables: Vec<Table> = Synced::IN_ORDER
            .into_iter()
            .filter(|synced| written.contains(synced))
            .map(Synced::table)
            .collect();
        if !tables.is_empty() {
            self.published(&tables)?;
        }
        Ok(applied)
    }
}

/// Up to `room` unsent rows of one table, in sending order.
fn unsent_in(connection: &Connection, synced: Synced, room: usize) -> Result<Vec<Row>, StoreError> {
    let limit = i64::try_from(room).unwrap_or(i64::MAX);
    let mut statement = connection
        .prepare(&format!(
            "SELECT * FROM {} WHERE dirty = 1 ORDER BY {} LIMIT ?1",
            synced.name(),
            synced.sending_order()
        ))
        .map_err(|error| {
            StoreError::database(format!("prepare unsent {}", synced.name()), &error)
        })?;
    let found = statement
        .query_map([limit], |row| Ok(synced.read(row)))
        .map_err(|error| StoreError::database(format!("list unsent {}", synced.name()), &error))?;
    let mut rows = Vec::new();
    for row in found {
        rows.push(row.map_err(|error| {
            StoreError::database(format!("read unsent {}", synced.name()), &error)
        })??);
    }
    Ok(rows)
}

/// This device's version of every row in `rows` that it holds, deleted ones included.
/// One query per table, the ids passed as one JSON parameter.
fn local_versions(
    connection: &Connection,
    rows: &[Row],
) -> Result<HashMap<(Synced, Uuid), Local>, StoreError> {
    let mut ids: HashMap<Synced, Vec<String>> = HashMap::new();
    for row in rows {
        ids.entry(Synced::of(row))
            .or_default()
            .push(row.id().to_string());
    }
    let mut held = HashMap::new();
    for (synced, wanted) in ids {
        let mut statement = connection
            .prepare(&format!(
                "SELECT id, updated_at, device_id, dirty FROM {}
                 WHERE id IN (SELECT value FROM json_each(?1))",
                synced.name()
            ))
            .map_err(|error| StoreError::database("prepare the local versions", &error))?;
        let found = statement
            .query_map([serde_json::json!(wanted).to_string()], |row| {
                Ok(read_local(synced, row))
            })
            .map_err(|error| StoreError::database("read the local versions", &error))?;
        for local in found {
            let (id, local) =
                local.map_err(|error| StoreError::database("read a local version", &error))??;
            held.insert((synced, id), local);
        }
    }
    Ok(held)
}

/// One row's id and sync state.
fn read_local(synced: Synced, row: &rusqlite::Row<'_>) -> Result<(Uuid, Local), StoreError> {
    let reader = Reader::new(synced.entity(), row)?;
    let device_id: DeviceId = reader.id("device_id")?;
    Ok((
        reader.id("id")?,
        Local {
            version: Version::new(reader.instant("updated_at")?, device_id),
            is_unsent: reader.flag("dirty")?,
        },
    ))
}

/// Refuses a batch that leaves a row pointing at one this device does not have, naming
/// the row, before the commit would refuse it without saying which.
fn refuse_dangling(connection: &Connection) -> Result<(), StoreError> {
    let dangling: Option<(String, i64, String)> = connection
        .query_row("PRAGMA foreign_key_check", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()
        .map_err(|error| StoreError::database("check the batch's references", &error))?;
    let Some((table, rowid, parent)) = dangling else {
        return Ok(());
    };
    let Some(synced) = Synced::IN_ORDER
        .into_iter()
        .find(|synced| synced.name() == table)
    else {
        return Err(StoreError::Invalid {
            entity: ENTITY,
            reason: format!("a row in {table} points at a {parent} row this device does not have"),
        });
    };
    let id: String = connection
        .query_row(
            &format!("SELECT id FROM {} WHERE rowid = ?1", synced.name()),
            [rowid],
            |row| row.get(0),
        )
        .map_err(|error| StoreError::database("name a row with a missing reference", &error))?;
    Err(StoreError::Invalid {
        entity: synced.entity(),
        reason: format!(
            "{id} from another device points at a {parent} row this device does not have"
        ),
    })
}

/// Writes one row from another device: inserted if new, every column replaced if not.
fn write(connection: &Connection, row: &Row) -> Result<(), StoreError> {
    let synced = Synced::of(row);
    let written = match row {
        Row::Account(account) => write_account(connection, account),
        Row::Category(category) => write_category(connection, category),
        Row::Recurring(series) => write_series(connection, series),
        Row::Transaction(transaction) => write_transaction(connection, transaction),
        Row::CategoryRule(rule) => write_rule(connection, rule),
        Row::Budget(budget) => write_budget(connection, budget),
    };
    written.map_err(|failure| match failure {
        Failure::Store(error) => error,
        Failure::Sql(error) => StoreError::database(
            format!(
                "write the {} {} from another device",
                synced.entity(),
                row.id()
            ),
            &error,
        ),
    })
}

/// A write that failed either preparing its values or in SQLite.
enum Failure {
    Store(StoreError),
    Sql(rusqlite::Error),
}

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

/// The four sync columns as stored.
struct Stamps {
    created_at: i64,
    updated_at: i64,
    deleted_at: Option<i64>,
    device_id: String,
}

fn stamps(entity: &'static str, sync: &mt_core::model::SyncMeta) -> Result<Stamps, StoreError> {
    Ok(Stamps {
        created_at: sql::millis_from_instant(entity, sync.created_at)?,
        updated_at: sql::millis_from_instant(entity, sync.updated_at)?,
        deleted_at: sync
            .deleted_at
            .map(|at| sql::millis_from_instant(entity, at))
            .transpose()?,
        device_id: sync.device_id.to_string(),
    })
}

fn write_account(connection: &Connection, account: &Account) -> Result<(), Failure> {
    let entity = Synced::Accounts.entity();
    let sync = stamps(entity, &account.sync)?;
    connection.execute(
        "INSERT INTO accounts (
             id, name, kind, currency, opening_balance_minor, sort_order, archived_at,
             created_at, updated_at, deleted_at, device_id, dirty
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0)
         ON CONFLICT (id) DO UPDATE SET
             name = excluded.name, kind = excluded.kind, currency = excluded.currency,
             opening_balance_minor = excluded.opening_balance_minor,
             sort_order = excluded.sort_order, archived_at = excluded.archived_at,
             created_at = excluded.created_at, updated_at = excluded.updated_at,
             deleted_at = excluded.deleted_at, device_id = excluded.device_id, dirty = 0",
        rusqlite::params![
            account.id.to_string(),
            account.name,
            account.kind.as_str(),
            account.currency.code(),
            account.opening_balance.minor(),
            account.sort_order,
            account
                .archived_at
                .map(|at| sql::millis_from_instant(entity, at))
                .transpose()?,
            sync.created_at,
            sync.updated_at,
            sync.deleted_at,
            sync.device_id,
        ],
    )?;
    Ok(())
}

fn write_category(connection: &Connection, category: &Category) -> Result<(), Failure> {
    let sync = stamps(Synced::Categories.entity(), &category.sync)?;
    connection.execute(
        "INSERT INTO categories (
             id, name, parent_id, kind, icon, is_system, sort_order,
             created_at, updated_at, deleted_at, device_id, dirty
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0)
         ON CONFLICT (id) DO UPDATE SET
             name = excluded.name, parent_id = excluded.parent_id, kind = excluded.kind,
             icon = excluded.icon, is_system = excluded.is_system,
             sort_order = excluded.sort_order,
             created_at = excluded.created_at, updated_at = excluded.updated_at,
             deleted_at = excluded.deleted_at, device_id = excluded.device_id, dirty = 0",
        rusqlite::params![
            category.id.to_string(),
            category.name,
            category.parent_id.map(|id| id.to_string()),
            category.kind.as_str(),
            category.icon,
            category.is_system,
            category.sort_order,
            sync.created_at,
            sync.updated_at,
            sync.deleted_at,
            sync.device_id,
        ],
    )?;
    Ok(())
}

fn write_series(connection: &Connection, series: &RecurringRule) -> Result<(), Failure> {
    let entity = Synced::Recurring.entity();
    let sync = stamps(entity, &series.sync)?;
    // `generated_through` is NULL for a new series and untouched for a known one: how far
    // this device has written the series is its own business.
    connection.execute(
        "INSERT INTO recurring (
             id, name, account_id, direction, amount_minor, currency, category_id, label,
             counterparty, freq, interval, by_month_day, by_weekday, starts_on, ends_on,
             generated_through, timezone, created_at, updated_at, deleted_at, device_id, dirty
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                   NULL, ?16, ?17, ?18, ?19, ?20, 0)
         ON CONFLICT (id) DO UPDATE SET
             name = excluded.name, account_id = excluded.account_id,
             direction = excluded.direction, amount_minor = excluded.amount_minor,
             currency = excluded.currency, category_id = excluded.category_id,
             label = excluded.label, counterparty = excluded.counterparty,
             freq = excluded.freq, interval = excluded.interval,
             by_month_day = excluded.by_month_day, by_weekday = excluded.by_weekday,
             starts_on = excluded.starts_on, ends_on = excluded.ends_on,
             timezone = excluded.timezone,
             created_at = excluded.created_at, updated_at = excluded.updated_at,
             deleted_at = excluded.deleted_at, device_id = excluded.device_id, dirty = 0",
        rusqlite::params![
            series.id.to_string(),
            series.name,
            series.account_id.to_string(),
            series.direction.as_str(),
            series.amount.minor(),
            series.amount.currency().code(),
            series.category_id.map(|id| id.to_string()),
            series.label,
            series.counterparty,
            series.freq.as_str(),
            series.interval,
            series.by_month_day,
            series.by_weekday,
            sql::date_text(entity, series.starts_on)?,
            series
                .ends_on
                .map(|day| sql::date_text(entity, day))
                .transpose()?,
            series.timezone,
            sync.created_at,
            sync.updated_at,
            sync.deleted_at,
            sync.device_id,
        ],
    )?;
    Ok(())
}

fn write_transaction(connection: &Connection, row: &Transaction) -> Result<(), Failure> {
    let entity = Synced::Transactions.entity();
    let sync = stamps(entity, &row.sync)?;
    connection.execute(
        "INSERT INTO transactions (
             id, account_id, direction, amount_minor, currency, booked_at,
             category_id, label, counterparty, note, status, source,
             source_ref, external_id, recurring_id, transfer_id,
             created_at, updated_at, deleted_at, device_id, dirty
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                   ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, 0)
         ON CONFLICT (id) DO UPDATE SET
             account_id = excluded.account_id, direction = excluded.direction,
             amount_minor = excluded.amount_minor, currency = excluded.currency,
             booked_at = excluded.booked_at, category_id = excluded.category_id,
             label = excluded.label, counterparty = excluded.counterparty,
             note = excluded.note, status = excluded.status, source = excluded.source,
             source_ref = excluded.source_ref, external_id = excluded.external_id,
             recurring_id = excluded.recurring_id, transfer_id = excluded.transfer_id,
             created_at = excluded.created_at, updated_at = excluded.updated_at,
             deleted_at = excluded.deleted_at, device_id = excluded.device_id, dirty = 0",
        rusqlite::params![
            row.id.to_string(),
            row.account_id.to_string(),
            row.direction.as_str(),
            row.amount.minor(),
            row.amount.currency().code(),
            sql::millis_from_instant(entity, row.booked_at)?,
            row.category_id.map(|id| id.to_string()),
            row.label,
            row.counterparty,
            row.note,
            row.status.as_str(),
            row.source.as_str(),
            row.source_ref,
            row.external_id,
            row.recurring_id.map(|id| id.to_string()),
            row.transfer_id.map(|id| id.to_string()),
            sync.created_at,
            sync.updated_at,
            sync.deleted_at,
            sync.device_id,
        ],
    )?;
    Ok(())
}

fn write_rule(connection: &Connection, rule: &CategoryRule) -> Result<(), Failure> {
    let sync = stamps(Synced::CategoryRules.entity(), &rule.sync)?;
    connection.execute(
        "INSERT INTO category_rules (
             id, pattern, matched_field, category_id, priority, is_regex, enabled, origin,
             pack_id, created_at, updated_at, deleted_at, device_id, dirty
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 0)
         ON CONFLICT (id) DO UPDATE SET
             pattern = excluded.pattern, matched_field = excluded.matched_field,
             category_id = excluded.category_id, priority = excluded.priority,
             is_regex = excluded.is_regex, enabled = excluded.enabled,
             origin = excluded.origin, pack_id = excluded.pack_id,
             created_at = excluded.created_at, updated_at = excluded.updated_at,
             deleted_at = excluded.deleted_at, device_id = excluded.device_id, dirty = 0",
        rusqlite::params![
            rule.id.to_string(),
            rule.pattern,
            rule.matched_field.as_str(),
            rule.category_id.to_string(),
            rule.priority,
            rule.is_regex,
            rule.enabled,
            rule.origin.as_str(),
            rule.pack_id.map(|id| id.to_string()),
            sync.created_at,
            sync.updated_at,
            sync.deleted_at,
            sync.device_id,
        ],
    )?;
    Ok(())
}

fn write_budget(connection: &Connection, budget: &Budget) -> Result<(), Failure> {
    let entity = Synced::Budgets.entity();
    let sync = stamps(entity, &budget.sync)?;
    connection.execute(
        "INSERT INTO budgets (
             id, category_id, period, cap_minor, currency, starts_on, ends_on, warn_at_bps,
             created_at, updated_at, deleted_at, device_id, dirty
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0)
         ON CONFLICT (id) DO UPDATE SET
             category_id = excluded.category_id, period = excluded.period,
             cap_minor = excluded.cap_minor, currency = excluded.currency,
             starts_on = excluded.starts_on, ends_on = excluded.ends_on,
             warn_at_bps = excluded.warn_at_bps,
             created_at = excluded.created_at, updated_at = excluded.updated_at,
             deleted_at = excluded.deleted_at, device_id = excluded.device_id, dirty = 0",
        rusqlite::params![
            budget.id.to_string(),
            budget.category_id.map(|id| id.to_string()),
            budget.period.as_str(),
            budget.cap.minor(),
            budget.cap.currency().code(),
            sql::date_text(entity, budget.starts_on)?,
            budget
                .ends_on
                .map(|day| sql::date_text(entity, day))
                .transpose()?,
            budget.warn_at_bps,
            sync.created_at,
            sync.updated_at,
            sync.deleted_at,
            sync.device_id,
        ],
    )?;
    Ok(())
}
