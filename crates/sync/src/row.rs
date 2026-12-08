//! A row as it travels between devices.

use mt_core::model::{
    Account, Budget, Category, CategoryRule, RecurringRule, SyncMeta, Transaction, ValidationError,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::version::Version;

/// One row of a synced table, whole, as one device sends it and another applies it.
///
/// The inbox, the CSV column mappings and the settings are not here: they describe one
/// device, not the ledger, and never leave it.
///
/// Its serde form is what a device's log carries (see [`crate::log`]), written as
/// `{"table": "transaction", "row": {...}}` with the row in its model's own serde form. That
/// makes the models' field names part of the format other devices read: renaming one means
/// a new log format, not a quiet change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "table", content = "row", rename_all = "snake_case")]
pub enum Row {
    /// A place money sits.
    Account(Account),
    /// A category, money in or money out.
    Category(Category),
    /// A regular payment.
    ///
    /// Its `generated_through` is how far the sending device has written the series' planned
    /// rows: that device's own progress, not an edit. A sender leaves it `None`, and a
    /// receiver ignores it and keeps its own.
    Recurring(RecurringRule),
    /// One movement of money.
    Transaction(Transaction),
    /// A pattern that files rows under a category.
    CategoryRule(CategoryRule),
    /// A spending limit.
    Budget(Budget),
}

impl Row {
    /// The row's id, which is the same on every device.
    #[must_use]
    pub const fn id(&self) -> Uuid {
        *match self {
            Self::Account(row) => row.id.as_uuid(),
            Self::Category(row) => row.id.as_uuid(),
            Self::Recurring(row) => row.id.as_uuid(),
            Self::Transaction(row) => row.id.as_uuid(),
            Self::CategoryRule(row) => row.id.as_uuid(),
            Self::Budget(row) => row.id.as_uuid(),
        }
    }

    /// The row's sync columns.
    #[must_use]
    pub const fn sync(&self) -> &SyncMeta {
        match self {
            Self::Account(row) => &row.sync,
            Self::Category(row) => &row.sync,
            Self::Recurring(row) => &row.sync,
            Self::Transaction(row) => &row.sync,
            Self::CategoryRule(row) => &row.sync,
            Self::Budget(row) => &row.sync,
        }
    }

    /// Which write of the row this copy is.
    #[must_use]
    pub fn version(&self) -> Version {
        Version::of(self.sync())
    }

    /// Checks the row on its own, as its model does.
    ///
    /// What needs other rows is not checked here, since those rows may arrive in the same
    /// batch. The store checks references and overlapping budgets once the batch is
    /// written; one level of category nesting and transfer pairs are not checked yet.
    ///
    /// # Errors
    /// [`ValidationError`] naming the first field that fails.
    pub fn validate(&self) -> Result<(), ValidationError> {
        match self {
            Self::Account(row) => row.validate(),
            Self::Category(row) => row.validate(),
            Self::Recurring(row) => row.validate(),
            Self::Transaction(row) => row.validate(),
            Self::CategoryRule(row) => row.validate(),
            Self::Budget(row) => row.validate(),
        }
    }
}
