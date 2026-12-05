//! A report on a period: what came in and went out, by category, and every row behind it.
//!
//! A report is the one thing that leaves the phone in a form other software reads, so it is
//! built here once and drawn by each app, rather than added up twice. Its totals are
//! [`crate::breakdown`]'s, for the same reason the Insights screen uses it: the two must
//! never disagree about the same month.
//!
//! ## Which rows
//!
//! Rows that happened: confirmed, not deleted, booked on a local date inside the period.
//! Planned and pending rows are what might happen, and a report is a record. Transfers
//! between the person's own accounts are listed, marked as transfers, because a statement
//! that hides money moving between accounts cannot be checked against the bank's; they are
//! left out of the totals, as the breakdown leaves them out.
//!
//! ## One section per currency
//!
//! Amounts in two currencies are never added together. A currency with no rows in the
//! period has no section, so a cedi-only person never sees an empty dollar table.
//!
//! ## The CSV
//!
//! One file, every section's rows, a currency column on each. Money in and money out are
//! separate unsigned columns so a spreadsheet sums each without reading a sign. Text is
//! quoted as RFC 4180 has it, and a cell that a spreadsheet would run as a formula is made
//! inert first: a payee called `=HYPERLINK(...)` arrives in a statement as easily as any.

use std::collections::HashMap;

use time::Date;

use crate::breakdown::{self, Breakdown};
use crate::budget::Period;
use crate::enums::{Direction, TxStatus};
use crate::ids::{AccountId, CategoryId};
use crate::ledger::{self, BalanceBasis, LedgerError};
use crate::model::{Account, Category, Transaction};
use crate::money::Money;
use crate::zone::Zone;

/// Said for a row's account when the account is not among those given. Rows of a deleted
/// account are deleted with it, so only a ledger out of step with itself reaches this.
pub const UNKNOWN_ACCOUNT: &str = "Unknown account";

/// Between a parent category's name and its child's, as a report names a child.
pub const CATEGORY_SEPARATOR: &str = " › ";

/// The CSV's first line.
pub const CSV_HEADER: &str =
    "Date,Account,Description,Payee,Category,Money in,Money out,Currency,Transfer,Note";

/// Tells a spreadsheet the file is UTF-8, so an accented payee does not arrive mangled.
const BYTE_ORDER_MARK: &str = "\u{feff}";

/// RFC 4180's line ending.
const CSV_LINE_END: &str = "\r\n";

/// A report on one period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The local dates covered, both ends inclusive.
    pub period: Period,
    /// One per currency with any row in the period, in the order the accounts hold them.
    pub sections: Vec<Section>,
}

/// One currency's part of a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// The totals, by category: exactly what the Insights breakdown shows.
    pub breakdown: Breakdown,
    /// Every row behind it, transfers included, oldest first.
    pub rows: Vec<Row>,
}

/// One row as a report shows it: names, not ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The local date it was booked on.
    pub date: Date,
    /// The account's name.
    pub account: String,
    /// What it was.
    pub label: String,
    /// Who with, if anyone was named.
    pub counterparty: Option<String>,
    /// The category's name, a child as `Parent › Child`; `None` for uncategorised.
    pub category: Option<String>,
    /// Which way the money went.
    pub direction: Direction,
    /// How much, always positive.
    pub amount: Money,
    /// Money moved between the person's own accounts: listed, but not in the totals.
    pub is_transfer: bool,
    /// The note, if any.
    pub note: Option<String>,
}

/// Builds the report on `period`, reading each row's local date in `zone`.
///
/// `transactions` may hold rows outside the period, or of any status; only the rows the
/// module docs describe are used.
///
/// # Errors
/// [`LedgerError`] if a total overflows, naming the row.
pub fn report<Z: Zone + Copy>(
    accounts: &[Account],
    transactions: &[Transaction],
    categories: &[Category],
    period: Period,
    zone: Z,
) -> Result<Report, LedgerError> {
    let account_names: HashMap<AccountId, &str> = accounts
        .iter()
        .map(|account| (account.id, account.name.as_str()))
        .collect();
    let category_names = category_names(categories);

    let mut happened: Vec<&Transaction> = transactions
        .iter()
        .filter(|row| {
            !row.sync.is_deleted()
                && row.status == TxStatus::Confirmed
                && period.contains(zone.local_date(row.booked_at))
        })
        .collect();
    happened.sort_by_key(|row| (row.booked_at, row.id));

    let mut sections = Vec::new();
    // Sections follow the currencies the accounts hold. A row in a currency no account
    // holds belongs to no account here, which only a ledger out of step with itself has,
    // and it is left out rather than given a section of its own.
    for currency in ledger::currencies_held(accounts) {
        let rows: Vec<Row> = happened
            .iter()
            .filter(|row| row.amount.currency() == currency)
            .map(|row| Row {
                date: zone.local_date(row.booked_at),
                account: account_names
                    .get(&row.account_id)
                    .map_or(UNKNOWN_ACCOUNT, |name| name)
                    .to_owned(),
                label: row.label.clone(),
                counterparty: row.counterparty.clone(),
                category: row
                    .category_id
                    .and_then(|id| category_names.get(&id).cloned()),
                direction: row.direction,
                amount: row.amount,
                is_transfer: row.is_transfer(),
                note: row.note.clone(),
            })
            .collect();
        if rows.is_empty() {
            continue;
        }
        let breakdown = breakdown::breakdown(
            currency,
            happened.iter().copied(),
            categories,
            period,
            zone,
            BalanceBasis::Confirmed,
        )?;
        sections.push(Section { breakdown, rows });
    }
    Ok(Report { period, sections })
}

/// Each live category's name as a report shows it: a child under a live parent as
/// `Parent › Child`.
fn category_names(categories: &[Category]) -> HashMap<CategoryId, String> {
    let live: HashMap<CategoryId, &Category> = categories
        .iter()
        .filter(|category| !category.sync.is_deleted())
        .map(|category| (category.id, category))
        .collect();
    live.values()
        .map(|category| {
            let name = match category.parent_id.and_then(|parent| live.get(&parent)) {
                Some(parent) => format!("{}{CATEGORY_SEPARATOR}{}", parent.name, category.name),
                None => category.name.clone(),
            };
            (category.id, name)
        })
        .collect()
}

/// The report's rows as one CSV file, header first, every section after the other.
#[must_use]
pub fn csv(report: &Report) -> String {
    let mut text = String::from(BYTE_ORDER_MARK);
    text.push_str(CSV_HEADER);
    text.push_str(CSV_LINE_END);
    for section in &report.sections {
        for row in &section.rows {
            let amount = row.amount.to_string();
            let (money_in, money_out) = match row.direction {
                Direction::In => (amount.as_str(), ""),
                Direction::Out => ("", amount.as_str()),
            };
            let cells = [
                row.date.to_string(),
                text_cell(&row.account),
                text_cell(&row.label),
                text_cell(row.counterparty.as_deref().unwrap_or("")),
                text_cell(row.category.as_deref().unwrap_or("")),
                money_in.to_owned(),
                money_out.to_owned(),
                row.amount.currency().code().to_owned(),
                if row.is_transfer { "yes" } else { "" }.to_owned(),
                text_cell(row.note.as_deref().unwrap_or("")),
            ];
            text.push_str(&cells.join(","));
            text.push_str(CSV_LINE_END);
        }
    }
    text
}

/// A text cell, made inert and quoted as needed.
///
/// A cell starting with `=`, `+`, `-`, `@`, a tab or a carriage return is one a spreadsheet
/// runs as a formula; a leading apostrophe makes it plain text, which is what the OWASP
/// guidance on CSV injection gives. Only text cells get this: an amount is written here and
/// never starts with a sign.
#[must_use]
pub fn text_cell(value: &str) -> String {
    let inert = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if inert.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", inert.replace('"', "\"\""))
    } else {
        inert
    }
}
