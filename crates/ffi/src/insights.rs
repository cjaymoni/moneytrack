//! The reports: money in and out by month, spending by day, by category, and each
//! account's balance ahead.
//!
//! Worked out here from the device's own ledger. Every figure, scale and height is
//! `mt-core`'s; what this module adds is one consistent read of the ledger and the shapes
//! that cross the bridge, which are the same on every platform so the screens all draw from
//! the same fields.
//!
//! ## The zone and the rows a month can hold
//!
//! A month is a run of local dates, so each row has to be placed on the reader's calendar,
//! and the zone table that does it only answers for the window it was built for. A row can
//! only land in a month if it was booked within a day of it — no zone is more than fourteen
//! hours from UTC — so a report hands the core only the rows booked within
//! [`COVERAGE_MARGIN`] of the months asked about, and checks the table covers those. Rows
//! further out could not change the answer, and the table needs to cover only the months on
//! the screen rather than the whole history.

use mt_core::budget::Period;
use mt_core::ledger::{self, BalanceBasis as CoreBasis};
use mt_core::model::{Account, Category, Transaction};
use mt_core::money::Money;
use mt_core::trend::Scale;
use mt_core::{breakdown, outlook, trend};
use time::{Duration, Month, OffsetDateTime, Time};

use crate::dto::{AccountDto, TransactionDto};
use crate::enums::BalanceBasis;
use crate::error::BridgeError;
use crate::scalar::{self, MoneyDto};
use crate::store::{Store, StoreError, account_out, blocking, transaction_out};
use crate::zone::{COVERAGE_MARGIN, ZoneDto, ZoneTable};

pub use mt_core::outlook::MOST_DAYS as MOST_OUTLOOK_DAYS;
pub use mt_core::trend::MOST_MONTHS as MOST_TREND_MONTHS;

/// A gridline: the amount it marks and its height on the scale, 0 to 10 000.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TickDto {
    /// The amount at this gridline.
    pub amount: MoneyDto,
    /// Its height on the scale, 0 to 10 000. For drawing and nothing else.
    pub level_bps: u16,
}

/// One month's money in and out, and where each sits on the trend's scale.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrendMonthDto {
    /// `YYYY-MM`.
    pub month: String,
    /// First local date counted, `YYYY-MM-DD`.
    pub starts_on: String,
    /// Last local date counted, inclusive.
    pub ends_on: String,
    /// Money that arrived.
    pub income: MoneyDto,
    /// As a positive amount.
    pub spending: MoneyDto,
    /// Income less spending.
    pub net: MoneyDto,
    /// For drawing and nothing else, 0 to 10 000.
    pub income_level_bps: u16,
    /// For drawing and nothing else, 0 to 10 000.
    pub spending_level_bps: u16,
}

/// Several months of money in and out in one currency, on one scale.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrendDto {
    /// ISO 4217 code.
    pub currency: String,
    /// Oldest first.
    pub months: Vec<TrendMonthDto>,
    /// From zero up to the top of the scale.
    pub ticks: Vec<TickDto>,
}

/// What left on one date, and its height on the month's scale.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DayDto {
    /// `YYYY-MM-DD`, on the reader's calendar.
    pub date: String,
    /// As a positive amount.
    pub spending: MoneyDto,
    /// For drawing and nothing else, 0 to 10 000.
    pub level_bps: u16,
}

/// One month's spending, day by day, in one currency.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DailyDto {
    /// ISO 4217 code.
    pub currency: String,
    /// First local date counted, `YYYY-MM-DD`.
    pub starts_on: String,
    /// Last local date counted, inclusive.
    pub ends_on: String,
    /// Everything spent in the month.
    pub total: MoneyDto,
    /// Every date of the month, days with nothing spent included.
    pub days: Vec<DayDto>,
    /// The gridlines, from zero up to the top of the scale.
    pub ticks: Vec<TickDto>,
}

/// A share in basis points and the words a person reads for it, `"34%"` or `"<1%"`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ShareDto {
    /// Out of 10 000.
    pub basis_points: u16,
    /// What a person reads: `"34%"`, or `"<1%"` for a sliver.
    pub label: String,
}

/// A child category within a line.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PartDto {
    /// The category.
    pub category_id: String,
    /// Its name.
    pub name: String,
    /// What it came to.
    pub total: MoneyDto,
    /// On the same scale as the lines.
    pub share: ShareDto,
}

/// A top-level category, or the rows filed under none, and what it came to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LineDto {
    /// Absent for rows filed under no category.
    pub category_id: Option<String>,
    /// Absent with the id.
    pub name: Option<String>,
    /// Its children included.
    pub total: MoneyDto,
    /// Its share of the side.
    pub share: ShareDto,
    /// What was filed under the category itself rather than a child.
    pub own: MoneyDto,
    /// `own` as a share of the side, on the same scale.
    pub own_share: ShareDto,
    /// Largest first.
    pub children: Vec<PartDto>,
}

/// One side of a breakdown.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SideDto {
    /// As a positive amount.
    pub total: MoneyDto,
    /// Largest first, rows filed under none last among equals.
    pub lines: Vec<LineDto>,
}

/// One month's money in and out in one currency, by category.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BreakdownDto {
    /// ISO 4217 code.
    pub currency: String,
    /// First local date counted, `YYYY-MM-DD`.
    pub starts_on: String,
    /// Last local date counted, inclusive.
    pub ends_on: String,
    /// Money that left.
    pub spending: SideDto,
    /// Money that arrived.
    pub income: SideDto,
    /// Income less spending.
    pub net: MoneyDto,
}

/// Whether, and when, an account runs out over a forecast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Shortfall {
    /// It stays at or above zero throughout.
    None,
    /// It is already below zero at the start.
    Already,
    /// A row ahead takes it below zero: [`OutlookDto::shortfall_transaction_id`].
    At,
}

/// A row ahead, and where it leaves the account.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OutlookPointDto {
    /// The row.
    pub transaction: TransactionDto,
    /// The balance once it has happened, walked by `mt-core`.
    pub balance_after: MoneyDto,
    /// On a scale that always includes zero, 0 to 10 000.
    pub level_bps: u16,
}

/// One account's balance from now to the end of the window.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OutlookDto {
    /// The account.
    pub account: AccountDto,
    /// What it holds counting only what has happened.
    pub confirmed: MoneyDto,
    /// What it will hold once every planned row has happened.
    pub projected: MoneyDto,
    /// RFC 3339.
    pub from: String,
    /// RFC 3339, inclusive.
    pub until: String,
    /// What it stands at at `from`, planned rows dated in the past included.
    pub start: MoneyDto,
    /// Where `start` sits on the line.
    pub start_level_bps: u16,
    /// Every row ahead in the window, oldest first.
    pub points: Vec<OutlookPointDto>,
    /// The lowest balance over the window, `start` included.
    pub low: MoneyDto,
    /// The row that brings it to `low`; absent when the low is `start`.
    pub low_transaction_id: Option<String>,
    /// The highest balance over the window, `start` included.
    pub high: MoneyDto,
    /// Where zero sits on the line.
    pub zero_level_bps: u16,
    /// Whether and when it runs out.
    pub shortfall: Shortfall,
    /// The row that first takes it below zero, when [`Shortfall::At`].
    pub shortfall_transaction_id: Option<String>,
}

#[uniffi::export(async_runtime = "tokio")]
impl Store {
    /// Money in and out for `months` months ending with `until_month` of `until_year`, one
    /// trend per currency held, counting what happened.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a month or count out of range, a zone table that does not
    /// cover the months, or a total that overflows; or a store error from the read.
    pub async fn trend(
        &self,
        until_year: i32,
        until_month: u8,
        months: u8,
        zone: ZoneDto,
    ) -> Result<Vec<TrendDto>, StoreError> {
        if !(1..=MOST_TREND_MONTHS).contains(&months) {
            return Err(BridgeError::OutOfRange {
                field: "months".to_owned(),
                value: months.to_string(),
            }
            .into());
        }
        let periods = trend::months_ending(until_year, month("until_month", until_month)?, months)
            .ok_or_else(|| BridgeError::OutOfRange {
                field: "until_year".to_owned(),
                value: format!("{until_year}-{until_month:02}"),
            })?;
        let span = span_of(&periods)?;
        let table = zone.to_table()?;
        let snapshot = blocking("read the ledger for a trend", {
            let store = self.device();
            move || store.snapshot()
        })
        .await?;

        let rows = rows_near(&snapshot.transactions, span, &table)?;
        ledger::currencies_held(&snapshot.accounts)
            .into_iter()
            .map(|currency| {
                let result = trend::trend(
                    currency,
                    rows.iter().copied(),
                    &periods,
                    &table,
                    CoreBasis::Confirmed,
                )
                .map_err(|reason| BridgeError::rule("trend", reason))?;
                trend_out(&result)
            })
            .collect()
    }

    /// One month's spending day by day, one per currency held, counting what happened.
    ///
    /// # Errors
    /// As [`Store::trend`].
    pub async fn daily(
        &self,
        year: i32,
        month: u8,
        zone: ZoneDto,
    ) -> Result<Vec<DailyDto>, StoreError> {
        let period = single_month(year, month)?;
        let table = zone.to_table()?;
        let snapshot = blocking("read the ledger for daily spending", {
            let store = self.device();
            move || store.snapshot()
        })
        .await?;

        let rows = rows_near(&snapshot.transactions, period, &table)?;
        ledger::currencies_held(&snapshot.accounts)
            .into_iter()
            .map(|currency| {
                let result = trend::daily(
                    currency,
                    rows.iter().copied(),
                    period,
                    &table,
                    CoreBasis::Confirmed,
                )
                .map_err(|reason| BridgeError::rule("daily", reason))?;
                daily_out(&result)
            })
            .collect()
    }

    /// One month's money in and out by category, one per currency held, on `basis`.
    ///
    /// # Errors
    /// As [`Store::trend`].
    pub async fn breakdown(
        &self,
        year: i32,
        month: u8,
        basis: BalanceBasis,
        zone: ZoneDto,
    ) -> Result<Vec<BreakdownDto>, StoreError> {
        let period = single_month(year, month)?;
        let table = zone.to_table()?;
        let snapshot = blocking("read the ledger for a breakdown", {
            let store = self.device();
            move || store.snapshot()
        })
        .await?;

        let rows = rows_near(&snapshot.transactions, period, &table)?;
        ledger::currencies_held(&snapshot.accounts)
            .into_iter()
            .map(|currency| {
                let result = breakdown::breakdown(
                    currency,
                    rows.iter().copied(),
                    &snapshot.categories,
                    period,
                    &table,
                    basis.into(),
                )
                .map_err(|reason| BridgeError::rule("breakdown", reason))?;
                breakdown_out(&result, &snapshot.categories)
            })
            .collect()
    }

    /// Where each account is headed over `days` days from `from`, and the first row that
    /// runs it short. One per account, never pooled; archived accounts are left out.
    ///
    /// No zone: a forecast is a run of instants, and nothing in it is a calendar date.
    ///
    /// # Errors
    /// [`StoreError::Value`] for an instant that does not parse, a window out of range, or
    /// rows that will not walk; or a store error from the read.
    pub async fn outlook(&self, from: String, days: u16) -> Result<Vec<OutlookDto>, StoreError> {
        let (from, until) = outlook_window(&from, days)?;
        let snapshot = blocking("read the ledger for a forecast", {
            let store = self.device();
            move || store.snapshot()
        })
        .await?;
        outlooks(&snapshot.accounts, &snapshot.transactions, from, until)
    }
}

/// The window an outlook covers: `from`, and `days` days after it.
///
/// # Errors
/// [`BridgeError`] for an instant that does not parse or a length outside 1 to
/// [`MOST_OUTLOOK_DAYS`].
pub(crate) fn outlook_window(
    from: &str,
    days: u16,
) -> Result<(OffsetDateTime, OffsetDateTime), BridgeError> {
    if !(1..=MOST_OUTLOOK_DAYS).contains(&days) {
        return Err(BridgeError::OutOfRange {
            field: "days".to_owned(),
            value: days.to_string(),
        });
    }
    let from = scalar::instant("from", from)?;
    let until = from
        .checked_add(Duration::days(i64::from(days)))
        .ok_or_else(|| BridgeError::OutOfRange {
            field: "from".to_owned(),
            value: format!("{days} days after {from}"),
        })?;
    Ok((from, until))
}

/// Each live account's outlook over the window, walked from `rows`.
///
/// # Errors
/// [`StoreError::Value`] for rows that will not walk.
pub(crate) fn outlooks(
    accounts: &[Account],
    rows: &[Transaction],
    from: OffsetDateTime,
    until: OffsetDateTime,
) -> Result<Vec<OutlookDto>, StoreError> {
    accounts
        .iter()
        .filter(|account| !account.is_archived())
        .map(|account| {
            let own: Vec<Transaction> = rows
                .iter()
                .filter(|row| row.account_id == account.id)
                .cloned()
                .collect();
            let walk = |basis| {
                ledger::walk(account, &own, basis)
                    .map_err(|reason| BridgeError::rule("walk", reason))
            };
            let confirmed = walk(CoreBasis::Confirmed)?;
            let projected = walk(CoreBasis::Projected)?;
            let ahead = outlook::outlook(&projected, from, until);
            outlook_out(
                account_out(account)?,
                confirmed.closing,
                projected.closing,
                &ahead,
            )
        })
        .collect()
}

/// A month number as the calendar's month.
fn month(field: &str, number: u8) -> Result<Month, BridgeError> {
    Month::try_from(number).map_err(|_| BridgeError::OutOfRange {
        field: field.to_owned(),
        value: number.to_string(),
    })
}

/// The local dates of one calendar month.
fn single_month(year: i32, number: u8) -> Result<Period, BridgeError> {
    trend::months_ending(year, month("month", number)?, 1)
        .and_then(|periods| periods.first().copied())
        .ok_or_else(|| BridgeError::OutOfRange {
            field: "year".to_owned(),
            value: format!("{year}-{number:02}"),
        })
}

/// From the first date of the first period to the last date of the last.
fn span_of(periods: &[Period]) -> Result<Period, BridgeError> {
    match (periods.first(), periods.last()) {
        (Some(first), Some(last)) => Ok(Period {
            starts_on: first.starts_on,
            ends_on: last.ends_on,
        }),
        _ => Err(BridgeError::OutOfRange {
            field: "months".to_owned(),
            value: "0".to_owned(),
        }),
    }
}

/// The rows booked close enough to `span` to land in it on some calendar, after checking the
/// zone table answers for every one of them. See the module docs.
pub(crate) fn rows_near<'a>(
    rows: &'a [Transaction],
    span: Period,
    table: &ZoneTable,
) -> Result<Vec<&'a Transaction>, BridgeError> {
    // Checked: at the calendar's ends the margin has no room, and a date that close to
    // year ±9999 is refused rather than allowed to overflow.
    let beyond_calendar = |field: &str, date: time::Date| BridgeError::OutOfRange {
        field: field.to_owned(),
        value: format!("{date} is too near the edge of the calendar"),
    };
    let first = span
        .starts_on
        .with_time(Time::MIDNIGHT)
        .assume_utc()
        .checked_sub(COVERAGE_MARGIN)
        .ok_or_else(|| beyond_calendar("starts_on", span.starts_on))?;
    let last = span
        .ends_on
        .next_day()
        .map_or(OffsetDateTime::new_utc(span.ends_on, Time::MAX), |day| {
            day.with_time(Time::MIDNIGHT).assume_utc()
        })
        .checked_add(COVERAGE_MARGIN)
        .ok_or_else(|| beyond_calendar("ends_on", span.ends_on))?;
    let near: Vec<&Transaction> = rows
        .iter()
        .filter(|row| row.booked_at >= first && row.booked_at <= last)
        .collect();
    if let (Some(earliest), Some(latest)) = (
        near.iter().map(|row| row.booked_at).min(),
        near.iter().map(|row| row.booked_at).max(),
    ) {
        table.check_covers("the rows near the dates asked about", earliest, latest)?;
    }
    Ok(near)
}

/// A scale's gridlines, each with its height.
fn ticks_out(scale: &Scale) -> Vec<TickDto> {
    scale
        .ticks
        .iter()
        .map(|tick| TickDto {
            amount: (*tick).into(),
            level_bps: scale.level_bps(*tick),
        })
        .collect()
}

fn trend_out(result: &trend::Trend) -> Result<TrendDto, StoreError> {
    let scale = &result.scale;
    let months = result
        .months
        .iter()
        .map(|flow| {
            let starts_on = flow.period.starts_on;
            Ok(TrendMonthDto {
                month: format!("{:04}-{:02}", starts_on.year(), u8::from(starts_on.month())),
                starts_on: scalar::format_date("month.starts_on", starts_on)?,
                ends_on: scalar::format_date("month.ends_on", flow.period.ends_on)?,
                income: flow.income.into(),
                spending: flow.spending.into(),
                net: flow.net.into(),
                income_level_bps: scale.level_bps(flow.income),
                spending_level_bps: scale.level_bps(flow.spending),
            })
        })
        .collect::<Result<Vec<_>, BridgeError>>()?;
    Ok(TrendDto {
        currency: result.currency.code().to_owned(),
        months,
        ticks: ticks_out(scale),
    })
}

fn daily_out(result: &trend::Daily) -> Result<DailyDto, StoreError> {
    let scale = &result.scale;
    let days = result
        .days
        .iter()
        .map(|day| {
            Ok(DayDto {
                date: scalar::format_date("day.date", day.date)?,
                spending: day.spending.into(),
                level_bps: scale.level_bps(day.spending),
            })
        })
        .collect::<Result<Vec<_>, BridgeError>>()?;
    Ok(DailyDto {
        currency: result.currency.code().to_owned(),
        starts_on: scalar::format_date("daily.starts_on", result.period.starts_on)?,
        ends_on: scalar::format_date("daily.ends_on", result.period.ends_on)?,
        total: result.total.into(),
        days,
        ticks: ticks_out(scale),
    })
}

fn share(basis_points: u16) -> ShareDto {
    ShareDto {
        basis_points,
        label: breakdown::share_label(basis_points).to_owned(),
    }
}

pub(crate) fn breakdown_out(
    result: &breakdown::Breakdown,
    categories: &[Category],
) -> Result<BreakdownDto, StoreError> {
    let name = |id: mt_core::ids::CategoryId| {
        categories
            .iter()
            .find(|category| category.id == id)
            .map(|category| category.name.clone())
    };
    let side = |side: &breakdown::Side| SideDto {
        total: side.total.into(),
        lines: side
            .lines
            .iter()
            .map(|line| LineDto {
                category_id: line.category.map(|id| id.to_string()),
                name: line.category.and_then(name),
                total: line.total.into(),
                share: share(line.share_bps),
                own: line.own.into(),
                own_share: share(line.own_share_bps),
                children: line
                    .children
                    .iter()
                    .map(|part| PartDto {
                        category_id: part.category.to_string(),
                        name: name(part.category).unwrap_or_default(),
                        total: part.total.into(),
                        share: share(part.share_bps),
                    })
                    .collect(),
            })
            .collect(),
    };
    Ok(BreakdownDto {
        currency: result.currency.code().to_owned(),
        starts_on: scalar::format_date("breakdown.starts_on", result.period.starts_on)?,
        ends_on: scalar::format_date("breakdown.ends_on", result.period.ends_on)?,
        spending: side(&result.spending),
        income: side(&result.income),
        net: result.net.into(),
    })
}

fn outlook_out(
    account: AccountDto,
    confirmed: Money,
    projected: Money,
    ahead: &outlook::Outlook<'_>,
) -> Result<OutlookDto, StoreError> {
    let points = ahead
        .points
        .iter()
        .map(|entry| {
            Ok(OutlookPointDto {
                transaction: transaction_out(entry.transaction)?,
                balance_after: entry.balance_after.into(),
                level_bps: ahead.level_bps(entry.balance_after),
            })
        })
        .collect::<Result<Vec<_>, StoreError>>()?;
    let (shortfall, shortfall_transaction_id) = match ahead.shortfall {
        outlook::Shortfall::None => (Shortfall::None, None),
        outlook::Shortfall::Already => (Shortfall::Already, None),
        outlook::Shortfall::At(entry) => (Shortfall::At, Some(entry.transaction.id.to_string())),
    };
    Ok(OutlookDto {
        account,
        confirmed: confirmed.into(),
        projected: projected.into(),
        from: scalar::format_instant("outlook.from", ahead.from)?,
        until: scalar::format_instant("outlook.until", ahead.until)?,
        start: ahead.start.into(),
        start_level_bps: ahead.level_bps(ahead.start),
        points,
        low: ahead.low.into(),
        low_transaction_id: ahead.low_at.map(|row| row.id.to_string()),
        high: ahead.high.into(),
        zero_level_bps: ahead.zero_level_bps(),
        shortfall,
        shortfall_transaction_id,
    })
}
