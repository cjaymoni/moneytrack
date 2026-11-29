//! Everything a report reads, read once.

use mt_core::model::{Account, Category, Transaction};

use crate::error::StoreError;
use crate::open::Store;
use crate::repo::{accounts, categories, transactions};

/// The accounts, rows and categories as they stood at one moment.
///
/// A report that read the accounts, then the rows, then the categories in three calls could
/// see a write land between them: a row in an account it never listed, or filed under a
/// category it cannot name. Read under one lock, the three agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// Every account not deleted, in display order.
    pub accounts: Vec<Account>,
    /// Every live row across every account.
    pub transactions: Vec<Transaction>,
    /// Every live category, in display order.
    pub categories: Vec<Category>,
}

impl Store {
    /// The accounts, rows and categories, read together.
    ///
    /// # Errors
    /// [`StoreError::Database`] if a query fails, or [`StoreError::UnreadableRow`] for a
    /// row that will not read back.
    pub fn snapshot(&self) -> Result<Snapshot, StoreError> {
        let connection = self.connection()?;
        Ok(Snapshot {
            accounts: accounts::all(&connection)?,
            transactions: transactions::all(&connection)?,
            categories: categories::all(&connection)?,
        })
    }
}
