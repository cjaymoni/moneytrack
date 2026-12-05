//! A report on a period, for the apps to draw as a PDF or hand over as a CSV.
//!
//! What goes in a report, and how its CSV is written, is `mt_core::report`'s; this module
//! reads the ledger, checks the dates and zone, and moves the result across.

use mt_core::budget::Period;
use mt_core::model::{Category, Transaction};
use mt_core::report::{self, Report};
use time::Date;

use crate::enums::Direction;
use crate::error::BridgeError;
use crate::insights::{BreakdownDto, breakdown_out, rows_near};
use crate::scalar::{self, MoneyDto};
use crate::store::{Store, StoreError, blocking};
use crate::zone::ZoneDto;

/// The longest period one report covers: a whole year, leap day included. A longer one is
/// a list nobody prints, and the ceiling keeps a mistyped year from reading a decade.
pub const MOST_REPORT_DAYS: i64 = 366;

/// A report on a period.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReportDto {
    /// First local date covered, `YYYY-MM-DD`.
    pub starts_on: String,
    /// Last local date covered, `YYYY-MM-DD`, inclusive.
    pub ends_on: String,
    /// One per currency with any row in the period; empty if nothing happened.
    pub sections: Vec<ReportSectionDto>,
}

/// One currency's part of a report.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReportSectionDto {
    /// The totals by category: exactly what the Insights breakdown shows for the period.
    pub breakdown: BreakdownDto,
    /// Every row behind it, transfers included, oldest first.
    pub rows: Vec<ReportRowDto>,
}

/// One row as a report shows it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReportRowDto {
    /// The local date it was booked on, `YYYY-MM-DD`.
    pub date: String,
    /// The account's name.
    pub account: String,
    /// What it was.
    pub label: String,
    /// Who with, if named.
    pub counterparty: Option<String>,
    /// The category, a child as `Parent › Child`; absent for uncategorised.
    pub category: Option<String>,
    /// Which way the money went.
    pub direction: Direction,
    /// How much, always positive.
    pub amount: MoneyDto,
    /// Money moved between the person's own accounts: listed, not in the totals.
    pub is_transfer: bool,
    /// The note, if any.
    pub note: Option<String>,
}

#[uniffi::export(async_runtime = "tokio")]
impl Store {
    /// The report on `starts_on` to `ends_on`, both local dates and inclusive, read in `zone`.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a date that will not read, an end before the start, a
    /// period longer than [`MOST_REPORT_DAYS`], or a zone that does not cover the rows; or
    /// a store error from the read.
    pub async fn report(
        &self,
        starts_on: String,
        ends_on: String,
        zone: ZoneDto,
    ) -> Result<ReportDto, StoreError> {
        let (made, categories) = self.build_report(&starts_on, &ends_on, &zone).await?;
        report_out(&made, &categories)
    }

    /// The same report as a CSV file: a header, then one line per row.
    ///
    /// # Errors
    /// As [`Store::report`].
    pub async fn report_csv(
        &self,
        starts_on: String,
        ends_on: String,
        zone: ZoneDto,
    ) -> Result<String, StoreError> {
        let (made, _) = self.build_report(&starts_on, &ends_on, &zone).await?;
        Ok(report::csv(&made))
    }
}

impl Store {
    async fn build_report(
        &self,
        starts_on: &str,
        ends_on: &str,
        zone: &ZoneDto,
    ) -> Result<(Report, Vec<Category>), StoreError> {
        let period = period(starts_on, ends_on)?;
        let table = zone.to_table()?;
        let snapshot = blocking("read the ledger for a report", {
            let store = self.device();
            move || store.snapshot()
        })
        .await?;
        let near: Vec<Transaction> = rows_near(&snapshot.transactions, period, &table)?
            .into_iter()
            .cloned()
            .collect();
        let made = report::report(
            &snapshot.accounts,
            &near,
            &snapshot.categories,
            period,
            &table,
        )
        .map_err(|reason| BridgeError::rule("report", reason))?;
        Ok((made, snapshot.categories))
    }
}

/// Reads and checks the period a report is asked for.
fn period(starts_on: &str, ends_on: &str) -> Result<Period, BridgeError> {
    let first: Date = scalar::date("starts_on", starts_on)?;
    let last: Date = scalar::date("ends_on", ends_on)?;
    if last < first {
        return Err(BridgeError::OutOfRange {
            field: "ends_on".to_owned(),
            value: format!("{ends_on} is before {starts_on}"),
        });
    }
    if (last - first).whole_days() >= MOST_REPORT_DAYS {
        return Err(BridgeError::OutOfRange {
            field: "ends_on".to_owned(),
            value: format!("{starts_on} to {ends_on} is longer than {MOST_REPORT_DAYS} days"),
        });
    }
    Ok(Period {
        starts_on: first,
        ends_on: last,
    })
}

/// Renders a report outward; `categories` names the breakdown's lines.
fn report_out(made: &Report, categories: &[Category]) -> Result<ReportDto, StoreError> {
    Ok(ReportDto {
        starts_on: scalar::format_date("starts_on", made.period.starts_on)?,
        ends_on: scalar::format_date("ends_on", made.period.ends_on)?,
        sections: made
            .sections
            .iter()
            .map(|section| {
                Ok(ReportSectionDto {
                    breakdown: breakdown_out(&section.breakdown, categories)?,
                    rows: section
                        .rows
                        .iter()
                        .map(|row| {
                            Ok(ReportRowDto {
                                date: scalar::format_date("date", row.date)?,
                                account: row.account.clone(),
                                label: row.label.clone(),
                                counterparty: row.counterparty.clone(),
                                category: row.category.clone(),
                                direction: row.direction.into(),
                                amount: row.amount.into(),
                                is_transfer: row.is_transfer,
                                note: row.note.clone(),
                            })
                        })
                        .collect::<Result<Vec<_>, StoreError>>()?,
                })
            })
            .collect::<Result<Vec<_>, StoreError>>()?,
    })
}
