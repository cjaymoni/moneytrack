//! Budgets: a spending limit on a category, or on everything, per week, month or year.

use mt_core::budget::period_containing;
use mt_core::enums::{BudgetPeriod, CategoryKind};
use mt_core::ids::{BudgetId, CategoryId};
use mt_core::model::{Budget, SyncMeta};
use mt_core::money::Money;
use time::{Date, Month};
use uuid::Uuid;

use crate::change::Table;
use crate::error::StoreError;
use crate::open::Store;
use crate::repo::categories;
use crate::sql::{self, Reader};

/// The table, for error messages.
const ENTITY: &str = "budget";

/// The warning a new budget gets unless told otherwise: at 80% of the limit.
pub const DEFAULT_WARN_BPS: u16 = 8_000;

/// What a caller supplies to set a budget. The dates are the store's: a limit counts from
/// the start of the period it is set in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewBudget {
    /// The category capped, children included; `None` caps all spending in the currency.
    pub category_id: Option<CategoryId>,
    /// How often it renews.
    pub period: BudgetPeriod,
    /// The limit. Its currency is the only one counted against it.
    pub cap: Money,
    /// Warn at this many basis points of the limit; 0 never warns.
    pub warn_at_bps: u16,
}

impl Store {
    /// Sets a budget from the start of the period `today` falls in — the 1st of the month,
    /// 1 January, or today itself for a weekly one — and returns it as written.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a category that does not exist, [`StoreError::Invalid`]
    /// for a category of money in, a limit the model refuses, or another live budget on the
    /// same scope, currency and period over the same dates; or [`StoreError::Database`].
    pub fn create_budget(&self, new: &NewBudget, today: Date) -> Result<Budget, StoreError> {
        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let budget = Budget {
            id: BudgetId::from(Uuid::now_v7()),
            category_id: new.category_id,
            period: new.period,
            cap: new.cap,
            starts_on: first_period_start(new.period, today),
            ends_on: None,
            warn_at_bps: new.warn_at_bps,
            sync: SyncMeta {
                created_at: now,
                updated_at: now,
                deleted_at: None,
                device_id: self.device_id(),
            },
        };

        let connection = self.connection()?;
        // Under the same lock as the insert: a budget set between the check and the write
        // would otherwise overlap this one unseen, and SQLite has no constraint to stop it.
        if let Some(category) = budget.category_id {
            let (name, kind) = categories::name_and_kind(&connection, category)?;
            if kind != CategoryKind::Expense {
                return Err(StoreError::Invalid {
                    entity: ENTITY,
                    reason: format!("“{name}” is money coming in, and a budget limits spending"),
                });
            }
        }
        let existing = all(&connection)?;
        refuse_overlap(&budget, &existing)?;
        insert(&connection, &budget)?;
        drop(connection);
        self.published(&[Table::Budgets])?;
        Ok(budget)
    }

    /// Changes a budget's limit and warning from the period `today` falls in.
    ///
    /// Earlier periods keep the limit they had. In the budget's first period that is simply
    /// an edit; after it, the budget is ended the day before this period and a new one takes
    /// over from here, in one transaction, and the new one is returned.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a budget that does not exist, [`StoreError::Invalid`] for
    /// a budget not running today, a limit in another currency, or one the model refuses;
    /// or [`StoreError::Database`].
    pub fn change_budget(
        &self,
        id: BudgetId,
        cap: Money,
        warn_at_bps: u16,
        today: Date,
    ) -> Result<Budget, StoreError> {
        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let mut connection = self.connection()?;
        let current = one(&connection, id)?;
        if cap.currency() != current.cap.currency() {
            return Err(StoreError::Invalid {
                entity: ENTITY,
                reason: format!(
                    "the limit is in {} and the budget is in {}",
                    cap.currency().code(),
                    current.cap.currency().code()
                ),
            });
        }
        let period = period_containing(&current, today).ok_or_else(|| StoreError::Invalid {
            entity: ENTITY,
            reason: "it is not running today, so there is no period to change".to_owned(),
        })?;
        let stamped = sql::millis_from_instant(ENTITY, now.max(current.sync.updated_at))?;

        let changed = if period.starts_on <= current.starts_on {
            let edited = Budget {
                cap,
                warn_at_bps,
                ..current.clone()
            };
            edited
                .validate()
                .map_err(|reason| StoreError::invalid(ENTITY, &reason))?;
            connection
                .execute(
                    "UPDATE budgets SET cap_minor = ?2, warn_at_bps = ?3, updated_at = max(updated_at + 1, ?4),
                         device_id = ?5, dirty = 1
                     WHERE id = ?1 AND deleted_at IS NULL",
                    rusqlite::params![
                        id.to_string(),
                        cap.minor(),
                        warn_at_bps,
                        stamped,
                        self.device_id().to_string()
                    ],
                )
                .map_err(|error| StoreError::database("change a budget", &error))?;
            // Read back, so the row handed out carries the stamp and device just written.
            one(&connection, id)?
        } else {
            let ends_on = period
                .starts_on
                .previous_day()
                .ok_or_else(|| StoreError::Invalid {
                    entity: ENTITY,
                    reason: "the period starts at the start of the calendar".to_owned(),
                })?;
            let successor = Budget {
                id: BudgetId::from(Uuid::now_v7()),
                cap,
                warn_at_bps,
                starts_on: period.starts_on,
                ends_on: None,
                sync: SyncMeta {
                    created_at: now,
                    updated_at: now,
                    deleted_at: None,
                    device_id: self.device_id(),
                },
                ..current.clone()
            };
            successor
                .validate()
                .map_err(|reason| StoreError::invalid(ENTITY, &reason))?;
            let transaction = connection
                .transaction()
                .map_err(|error| StoreError::database("begin a budget change", &error))?;
            transaction
                .execute(
                    "UPDATE budgets SET ends_on = ?2, updated_at = max(updated_at + 1, ?3), device_id = ?4, dirty = 1
                     WHERE id = ?1 AND deleted_at IS NULL",
                    rusqlite::params![
                        id.to_string(),
                        sql::date_text(ENTITY, ends_on)?,
                        stamped,
                        self.device_id().to_string()
                    ],
                )
                .map_err(|error| StoreError::database("end a budget", &error))?;
            insert(&transaction, &successor)?;
            transaction
                .commit()
                .map_err(|error| StoreError::database("commit a budget change", &error))?;
            successor
        };
        drop(connection);
        self.published(&[Table::Budgets])?;
        Ok(changed)
    }

    /// Removes a budget. Its past periods go with it: a budget is a plan, not a record.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a budget that does not exist, or [`StoreError::Database`].
    pub fn delete_budget(&self, id: BudgetId) -> Result<(), StoreError> {
        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let connection = self.connection()?;
        let current = one(&connection, id)?;
        let stamped = sql::millis_from_instant(ENTITY, now.max(current.sync.updated_at))?;
        connection
            .execute(
                "UPDATE budgets SET deleted_at = ?2, updated_at = max(updated_at + 1, ?2), device_id = ?3, dirty = 1
                 WHERE id = ?1 AND deleted_at IS NULL",
                rusqlite::params![id.to_string(), stamped, self.device_id().to_string()],
            )
            .map_err(|error| StoreError::database("remove a budget", &error))?;
        drop(connection);
        self.published(&[Table::Budgets])
    }

    /// Every live budget, oldest first.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the query fails, or [`StoreError::UnreadableRow`].
    pub fn budgets(&self) -> Result<Vec<Budget>, StoreError> {
        all(&*self.connection()?)
    }
}

/// Where a new budget's first period starts, for one set on `today`.
fn first_period_start(period: BudgetPeriod, today: Date) -> Date {
    match period {
        BudgetPeriod::Weekly => today,
        BudgetPeriod::Monthly => today.replace_day(1).unwrap_or(today),
        BudgetPeriod::Yearly => {
            Date::from_calendar_date(today.year(), Month::January, 1).unwrap_or(today)
        }
    }
}

/// Refuses a budget that another live one already covers, pointing at the one to change.
fn refuse_overlap(budget: &Budget, existing: &[Budget]) -> Result<(), StoreError> {
    budget
        .validate_against(existing)
        .map_err(|reason| match reason {
            mt_core::model::ValidationError::SelfReference { .. } => StoreError::Invalid {
                entity: ENTITY,
                reason: format!(
                    "there is already a {} {} cap on this; change that one instead",
                    budget.period.as_str(),
                    budget.cap.currency().code()
                ),
            },
            other => StoreError::invalid(ENTITY, &other),
        })
}

/// Writes one budget row.
fn insert(connection: &rusqlite::Connection, budget: &Budget) -> Result<(), StoreError> {
    let stamped = sql::millis_from_instant(ENTITY, budget.sync.created_at)?;
    connection
        .execute(
            "INSERT INTO budgets (
                 id, category_id, period, cap_minor, currency, starts_on, ends_on,
                 warn_at_bps, created_at, updated_at, deleted_at, device_id
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, NULL, ?10)",
            rusqlite::params![
                budget.id.to_string(),
                budget.category_id.map(|id| id.to_string()),
                budget.period.as_str(),
                budget.cap.minor(),
                budget.cap.currency().code(),
                sql::date_text(ENTITY, budget.starts_on)?,
                budget
                    .ends_on
                    .map(|day| sql::date_text(ENTITY, day))
                    .transpose()?,
                budget.warn_at_bps,
                stamped,
                budget.sync.device_id.to_string(),
            ],
        )
        .map_err(|error| StoreError::database("insert a budget", &error))?;
    Ok(())
}

/// Every live budget, oldest first, on a connection the caller already holds.
pub(crate) fn all(connection: &rusqlite::Connection) -> Result<Vec<Budget>, StoreError> {
    let mut statement = connection
        .prepare("SELECT * FROM budgets WHERE deleted_at IS NULL ORDER BY created_at, id")
        .map_err(|error| StoreError::database("prepare the budget list", &error))?;
    let rows = statement
        .query_map([], |row| Ok(read(row)))
        .map_err(|error| StoreError::database("list budgets", &error))?;
    let mut budgets = Vec::new();
    for row in rows {
        budgets.push(row.map_err(|error| StoreError::database("read a budget", &error))??);
    }
    Ok(budgets)
}

/// One live budget.
fn one(connection: &rusqlite::Connection, id: BudgetId) -> Result<Budget, StoreError> {
    let found = connection.query_row(
        "SELECT * FROM budgets WHERE id = ?1 AND deleted_at IS NULL",
        [id.to_string()],
        |row| Ok(read(row)),
    );
    match found {
        Ok(budget) => budget,
        Err(rusqlite::Error::QueryReturnedNoRows) => Err(StoreError::NotFound {
            entity: ENTITY,
            id: id.to_string(),
        }),
        Err(error) => Err(StoreError::database("read a budget", &error)),
    }
}

/// Reads one row.
pub(crate) fn read(row: &rusqlite::Row<'_>) -> Result<Budget, StoreError> {
    let reader = Reader::new(ENTITY, row)?;
    let currency = reader.currency("currency")?;
    Ok(Budget {
        id: reader.id("id")?,
        category_id: reader.optional_id("category_id")?,
        period: reader.variant("period")?,
        cap: reader.money("cap_minor", currency)?,
        starts_on: reader.date("starts_on")?,
        ends_on: reader.optional_date("ends_on")?,
        warn_at_bps: reader.narrowed("warn_at_bps")?,
        sync: SyncMeta {
            created_at: reader.instant("created_at")?,
            updated_at: reader.instant("updated_at")?,
            deleted_at: reader.optional_instant("deleted_at")?,
            device_id: reader.id("device_id")?,
        },
    })
}
