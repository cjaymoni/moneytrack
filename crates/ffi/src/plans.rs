//! Plans: budgets, repeating series, and marking a planned row as happened.
//!
//! The rules are `mt-core`'s and the writes `mt-store`'s; this module carries them across
//! and shapes what the screens show — each budget with its name and where it stands now and
//! with planned payments, each series with its account and next date — the same pieces the
//! web's screens are drawn from.

use std::collections::HashMap;

use mt_core::budget::{self, CategoryTree, period_containing};
use mt_core::ids::{AccountId, BudgetId, RecurringId, TxId};
use mt_core::ledger::BalanceBasis as CoreBasis;
use mt_core::model::{Budget, Category, Transaction};
use mt_core::recurrence;
use mt_core::zone::series_zone_name;
use mt_store::{NewBudget, NewRecurring};
use time::{Date, Duration, OffsetDateTime, Time, UtcOffset};

use crate::api::{BudgetStatusDto, budget_status_out};
use crate::dto::{BudgetDto, RecurringRuleDto, TransactionDto};
use crate::enums::{BudgetPeriod, Direction, RecurrenceFreq};
use crate::error::BridgeError;
use crate::scalar::{self, MoneyDto};
use crate::store::{Store, StoreError, blocking, transaction_out};
use crate::zone::{COVERAGE_MARGIN, ZoneDto, ZoneTable};

/// What a budget is called when it caps everything.
pub const ALL_SPENDING: &str = "All spending";

/// What a budget is called when its category has since been removed.
pub const REMOVED_CATEGORY: &str = "A removed category";

/// How far ahead a series' next date is looked for, as on the server.
const NEXT_WITHIN_DAYS: i64 = 366;

/// The shorter look the server falls back to when a year holds too many rows to generate.
const NEXT_FALLBACK_DAYS: i64 = 31;

/// What a person supplies to set a budget.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NewBudgetDto {
    /// The category capped, children included; absent caps all spending.
    pub category_id: Option<String>,
    /// How often it renews.
    pub period: BudgetPeriod,
    /// The limit; its currency is the only one counted.
    pub cap: MoneyDto,
    /// Warn at this many basis points of the limit; 0 never warns.
    pub warn_at_bps: u16,
}

/// A budget as its screen shows it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BudgetViewDto {
    /// The budget itself.
    pub budget: BudgetDto,
    /// Its category's name, [`ALL_SPENDING`], or [`REMOVED_CATEGORY`].
    pub name: String,
    /// Where it stands today, counting what has happened; absent when it is not running.
    pub now: Option<BudgetStatusDto>,
    /// Where planned payments this period take it; absent when it is not running.
    pub expected: Option<BudgetStatusDto>,
}

/// What a person supplies to start a series.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NewRecurringDto {
    /// The account its rows land in.
    pub account_id: String,
    /// In or out.
    pub direction: Direction,
    /// Each row's amount, in the account's currency.
    pub amount: MoneyDto,
    /// Each row's category.
    pub category_id: Option<String>,
    /// Each row's label.
    pub label: String,
    /// Each row's counterparty.
    pub counterparty: Option<String>,
    /// Daily, weekly, monthly or yearly.
    pub freq: RecurrenceFreq,
    /// Every `interval` of them.
    pub interval: u16,
    /// The first date, `YYYY-MM-DD`; the weekday or day of the month it keeps.
    pub starts_on: String,
    /// The last date it may fall on, `YYYY-MM-DD`.
    pub ends_on: Option<String>,
    /// The offset the person is at now, in seconds east of UTC. The series is reckoned at
    /// it for good, and stored in the spelling every client reads (`Africa/Accra` or
    /// `UTC+01:00`), so its rows land on the same days wherever it is topped up.
    pub offset_seconds: i32,
}

/// What one top-up did.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TopUpDto {
    /// Rows written across every series that topped up.
    pub written: u32,
    /// One line per series that would not top up, naming it and why; the rest did.
    pub failed: Vec<String>,
}

/// A series as its screen shows it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RecurringViewDto {
    /// The series itself.
    pub rule: RecurringRuleDto,
    /// The name of the account its rows land in.
    pub account_name: String,
    /// Its next date from today, `YYYY-MM-DD`; absent once it has ended.
    pub next_on: Option<String>,
}

#[uniffi::export(async_runtime = "tokio")]
impl Store {
    /// Sets a budget from the start of the period `today` falls in.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a value that will not convert, [`StoreError::NotFound`] for
    /// a category that does not exist, [`StoreError::Invalid`] for a category of money in,
    /// a limit the model refuses, or one that overlaps another; or a database error.
    pub async fn create_budget(
        &self,
        budget: NewBudgetDto,
        today: String,
    ) -> Result<BudgetDto, StoreError> {
        let new = NewBudget {
            category_id: scalar::optional_id("budget.category_id", budget.category_id.as_ref())?,
            period: budget.period.into(),
            cap: budget.cap.parse("budget.cap")?,
            warn_at_bps: budget.warn_at_bps,
        };
        let today = scalar::date("today", &today)?;
        let store = self.device();
        let written = blocking("set a budget", move || store.create_budget(&new, today)).await?;
        Ok(BudgetDto::from_core(&written)?)
    }

    /// Changes a budget's limit and warning from the period `today` falls in; earlier
    /// periods keep theirs. Returns the budget now in force, which may have a new id.
    ///
    /// # Errors
    /// As [`Store::create_budget`], or [`StoreError::Invalid`] for a budget not running.
    pub async fn change_budget(
        &self,
        budget_id: String,
        cap: MoneyDto,
        warn_at_bps: u16,
        today: String,
    ) -> Result<BudgetDto, StoreError> {
        let id: BudgetId = scalar::id("budget_id", &budget_id)?;
        let cap = cap.parse("cap")?;
        let today = scalar::date("today", &today)?;
        let store = self.device();
        let changed = blocking("change a budget", move || {
            store.change_budget(id, cap, warn_at_bps, today)
        })
        .await?;
        Ok(BudgetDto::from_core(&changed)?)
    }

    /// Removes a budget.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a budget that does not exist, or a database error.
    pub async fn delete_budget(&self, budget_id: String) -> Result<(), StoreError> {
        let id: BudgetId = scalar::id("budget_id", &budget_id)?;
        let store = self.device();
        blocking("remove a budget", move || store.delete_budget(id)).await
    }

    /// Every budget with its name and where it stands on `today`, now and with this
    /// period's planned payments.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a date that will not read, a zone table that does not cover
    /// the periods, or a budget that cannot be evaluated; or a database error.
    pub async fn budget_views(
        &self,
        today: String,
        zone: ZoneDto,
    ) -> Result<Vec<BudgetViewDto>, StoreError> {
        let today = scalar::date("today", &today)?;
        let table = zone.to_table()?;
        let snapshot = blocking("read the ledger for budgets", {
            let store = self.device();
            move || store.snapshot()
        })
        .await?;

        let tree = CategoryTree::build(&snapshot.categories);
        let periods: Vec<budget::Period> = snapshot
            .budgets
            .iter()
            .filter_map(|each| period_containing(each, today))
            .collect();
        let rows = rows_in_periods(&snapshot.transactions, &periods, &table)?;
        snapshot
            .budgets
            .iter()
            .map(|each| budget_view(each, &tree, &snapshot.categories, &rows, today, &table))
            .collect()
    }

    /// Starts a series and writes its planned rows for the year ahead.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a value that will not convert or a zone table that does not
    /// cover the dates; [`StoreError::NotFound`] for an account or category that does not
    /// exist; [`StoreError::Invalid`] for a series the store refuses; or a database error.
    pub async fn create_recurring(
        &self,
        series: NewRecurringDto,
        today: String,
    ) -> Result<RecurringRuleDto, StoreError> {
        let offset = UtcOffset::from_whole_seconds(series.offset_seconds).map_err(|_| {
            BridgeError::OutOfRange {
                field: "recurring.offset_seconds".to_owned(),
                value: series.offset_seconds.to_string(),
            }
        })?;
        let new = NewRecurring {
            account_id: scalar::id("recurring.account_id", &series.account_id)?,
            direction: series.direction.into(),
            amount: series.amount.parse("recurring.amount")?,
            category_id: scalar::optional_id("recurring.category_id", series.category_id.as_ref())?,
            label: series.label,
            counterparty: series.counterparty,
            freq: series.freq.into(),
            interval: series.interval,
            starts_on: scalar::date("recurring.starts_on", &series.starts_on)?,
            ends_on: scalar::optional_date("recurring.ends_on", series.ends_on.as_ref())?,
            timezone: series_zone_name(offset),
        };
        let today = scalar::date("today", &today)?;
        let store = self.device();
        let written = blocking("start a series", move || {
            store.create_recurring(&new, today)
        })
        .await?;
        Ok(RecurringRuleDto::from_core(&written)?)
    }

    /// Writes the next stretch of planned rows for every series that has fallen behind,
    /// each in its own zone. Run it on opening; most days it writes nothing. A series that
    /// will not top up is named in [`TopUpDto::failed`] and the rest still do.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a date that will not read, or a database error.
    pub async fn top_up(&self, today: String) -> Result<TopUpDto, StoreError> {
        let today = scalar::date("today", &today)?;
        let store = self.device();
        let topped = blocking("top up the series", move || store.top_up(today)).await?;
        Ok(TopUpDto {
            written: u32::try_from(topped.written).unwrap_or(u32::MAX),
            failed: topped
                .failed
                .iter()
                .map(|(id, reason)| format!("series {id}: {reason}"))
                .collect(),
        })
    }

    /// Stops a series: no more rows, and its planned rows still to come are removed.
    /// Returns how many were removed.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a series that does not exist, or a database error.
    pub async fn stop_recurring(&self, recurring_id: String) -> Result<u32, StoreError> {
        let id: RecurringId = scalar::id("recurring_id", &recurring_id)?;
        let store = self.device();
        let removed = blocking("stop a series", move || store.stop_recurring(id)).await?;
        Ok(u32::try_from(removed).unwrap_or(u32::MAX))
    }

    /// Every series with its account's name and its next date from `today`.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a date that will not read, or a database error.
    pub async fn recurring_views(
        &self,
        today: String,
    ) -> Result<Vec<RecurringViewDto>, StoreError> {
        let today = scalar::date("today", &today)?;
        let (rules, accounts) = blocking("list the series", {
            let store = self.device();
            move || Ok((store.recurring_rules()?, store.accounts()?))
        })
        .await?;
        let names: HashMap<AccountId, String> = accounts
            .into_iter()
            .map(|account| (account.id, account.name))
            .collect();
        rules
            .iter()
            .map(|rule| {
                let next = next_on(rule, today)?;
                Ok(RecurringViewDto {
                    rule: RecurringRuleDto::from_core(rule)?,
                    account_name: names.get(&rule.account_id).cloned().unwrap_or_default(),
                    next_on: next
                        .map(|day| scalar::format_date("next_on", day))
                        .transpose()?,
                })
            })
            .collect()
    }

    /// Marks a planned row as happened — paid, or received — and returns it as it stands.
    ///
    /// # Errors
    /// [`StoreError::Value`] for an id that is not a UUID, [`StoreError::NotFound`] if the
    /// row does not exist, or a database error.
    pub async fn mark_happened(
        &self,
        transaction_id: String,
    ) -> Result<TransactionDto, StoreError> {
        let id: TxId = scalar::id("transaction_id", &transaction_id)?;
        let store = self.device();
        let settled = blocking("mark a transaction as happened", move || {
            store.mark_happened(id)
        })
        .await?;
        transaction_out(&settled)
    }
}

/// A series' next date from `today`, as the server finds it: within a year, or within a
/// month when a year holds more rows than one call generates (a daily series). `None` means
/// it has ended; anything that will not generate is an error, never a quiet "ended".
fn next_on(rule: &mt_core::model::RecurringRule, today: Date) -> Result<Option<Date>, BridgeError> {
    let within = |days: i64| recurrence::occurrences(rule, today, today + Duration::days(days));
    let dates = match within(NEXT_WITHIN_DAYS) {
        Ok(dates) => dates,
        Err(_) => {
            within(NEXT_FALLBACK_DAYS).map_err(|reason| BridgeError::rule("recurrence", reason))?
        }
    };
    Ok(dates.first().copied())
}

/// The rows that can fall in any of `periods` on some calendar, after checking the zone
/// table answers for them. As for the reports: a row more than a day outside cannot.
fn rows_in_periods<'a>(
    rows: &'a [Transaction],
    periods: &[budget::Period],
    table: &ZoneTable,
) -> Result<Vec<&'a Transaction>, BridgeError> {
    let (Some(first), Some(last)) = (
        periods.iter().map(|period| period.starts_on).min(),
        periods.iter().map(|period| period.ends_on).max(),
    ) else {
        return Ok(Vec::new());
    };
    let from = first.with_time(Time::MIDNIGHT).assume_utc() - COVERAGE_MARGIN;
    let through = last
        .next_day()
        .map_or(OffsetDateTime::new_utc(last, Time::MAX), |day| {
            day.with_time(Time::MIDNIGHT).assume_utc()
        })
        + COVERAGE_MARGIN;
    let near: Vec<&Transaction> = rows
        .iter()
        .filter(|row| row.booked_at >= from && row.booked_at <= through)
        .collect();
    if let (Some(earliest), Some(latest)) = (
        near.iter().map(|row| row.booked_at).min(),
        near.iter().map(|row| row.booked_at).max(),
    ) {
        table.check_covers("the rows in the budgets' periods", earliest, latest)?;
    }
    Ok(near)
}

/// One budget's name and standing.
fn budget_view(
    each: &Budget,
    tree: &CategoryTree,
    categories: &[Category],
    rows: &[&Transaction],
    today: Date,
    table: &ZoneTable,
) -> Result<BudgetViewDto, StoreError> {
    let name = match each.category_id {
        None => ALL_SPENDING.to_owned(),
        Some(id) => categories
            .iter()
            .find(|category| category.id == id)
            .map_or_else(
                || REMOVED_CATEGORY.to_owned(),
                |category| category.name.clone(),
            ),
    };
    let standing = |basis| {
        budget::evaluate(each, tree, rows.iter().copied(), today, basis, table)
            .map_err(|reason| BridgeError::rule("budget", reason))?
            .as_ref()
            .map(budget_status_out)
            .transpose()
    };
    Ok(BudgetViewDto {
        budget: BudgetDto::from_core(each)?,
        name,
        now: standing(CoreBasis::Confirmed)?,
        expected: standing(CoreBasis::Projected)?,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use mt_core::enums::{Direction, RecurrenceFreq};
    use mt_core::ids::{AccountId, DeviceId, RecurringId};
    use mt_core::model::{RecurringRule, SyncMeta};
    use mt_core::money::{Currency, Money};
    use time::macros::{date, datetime};
    use uuid::Uuid;

    use super::next_on;

    fn rule(interval: u16) -> RecurringRule {
        RecurringRule {
            id: RecurringId::from(Uuid::now_v7()),
            name: "Rent".to_owned(),
            account_id: AccountId::from(Uuid::now_v7()),
            direction: Direction::Out,
            amount: Money::new(100, Currency::parse("GHS").unwrap()),
            category_id: None,
            label: "Rent".to_owned(),
            counterparty: None,
            freq: RecurrenceFreq::Monthly,
            interval,
            by_month_day: Some(1),
            by_weekday: None,
            starts_on: date!(2026 - 12 - 01),
            ends_on: Some(date!(2027 - 03 - 01)),
            generated_through: None,
            timezone: "Africa/Accra".to_owned(),
            sync: SyncMeta {
                created_at: datetime!(2026-11-10 09:00 UTC),
                updated_at: datetime!(2026-11-10 09:00 UTC),
                deleted_at: None,
                device_id: DeviceId::from(Uuid::now_v7()),
            },
        }
    }

    #[test]
    fn the_next_date_is_found_and_an_ended_series_has_none() {
        assert_eq!(
            next_on(&rule(1), date!(2026 - 11 - 10)).unwrap(),
            Some(date!(2026 - 12 - 01))
        );
        assert_eq!(next_on(&rule(1), date!(2027 - 06 - 01)).unwrap(), None);
    }

    #[test]
    fn a_series_that_will_not_generate_is_an_error_not_an_ending() {
        // An interval of nothing fails the core's own checks, as a corrupt synced row would.
        assert!(next_on(&rule(0), date!(2026 - 11 - 10)).is_err());
    }
}
