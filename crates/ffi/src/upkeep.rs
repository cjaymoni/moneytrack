//! Upkeep: counting an account, changing the category list, and sorting rows into
//! categories with a learned rule. The rules are `mt-core`'s and the writes `mt-store`'s;
//! this module carries them across.

use mt_core::ids::{AccountId, CategoryId, TxId};
use mt_store::{Lesson, NewCategory};

use crate::dto::{CategoryDto, TransactionDto};
use crate::enums::{CategoryKind, MatchedField};
use crate::error::BridgeError;
use crate::scalar::{self, MoneyDto};
use crate::store::{Store, StoreError, blocking, category_out, transaction_out};

/// What counting an account found.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReconciledDto {
    /// What the ledger said the account held at the moment of the count.
    pub ledger: MoneyDto,
    /// What was counted.
    pub counted: MoneyDto,
    /// The row that makes the two agree; absent when they already did.
    pub adjustment: Option<TransactionDto>,
}

/// What a person supplies to add a category.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NewCategoryDto {
    /// What it is called.
    pub name: String,
    /// Money in or money out.
    pub kind: CategoryKind,
    /// The category it sits inside, one level only, of the same kind.
    pub parent_id: Option<String>,
}

/// "File future rows from this payee the same way".
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LessonDto {
    /// The counterparty or the label.
    pub matched_field: MatchedField,
    /// What it held.
    pub pattern: String,
}

#[uniffi::export(async_runtime = "tokio")]
impl Store {
    /// Corrects an account to what was counted in it at `at` (RFC 3339): one confirmed
    /// adjustment row if the count differs from the confirmed balance, nothing if it agrees.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a value that will not convert, [`StoreError::NotFound`] for
    /// an account that does not exist, [`StoreError::Invalid`] for a count in another
    /// currency, or a store error from the walk or the write.
    pub async fn reconcile(
        &self,
        account_id: String,
        counted: MoneyDto,
        at: String,
    ) -> Result<ReconciledDto, StoreError> {
        let account: AccountId = scalar::id("account_id", &account_id)?;
        let counted = counted.parse("counted")?;
        let at = scalar::instant("at", &at)?;
        let store = self.device();
        let found = blocking("count an account", move || {
            store.reconcile(account, counted, at)
        })
        .await?;
        Ok(ReconciledDto {
            ledger: found.ledger.into(),
            counted: found.counted.into(),
            adjustment: found.adjustment.as_ref().map(transaction_out).transpose()?,
        })
    }

    /// Deletes a row, keeping a tombstone for sync.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a row that does not exist, [`StoreError::Invalid`] for a
    /// leg of a transfer, or a database error.
    pub async fn delete_transaction(&self, transaction_id: String) -> Result<(), StoreError> {
        let id: TxId = scalar::id("transaction_id", &transaction_id)?;
        let store = self.device();
        blocking("delete a transaction", move || store.delete_transaction(id)).await
    }

    /// Adds a category at the end of the list.
    ///
    /// # Errors
    /// [`StoreError::Value`] for an id that is not a UUID, [`StoreError::NotFound`] for a
    /// parent that does not exist, [`StoreError::Invalid`] for a parent of the other kind or
    /// already inside another, or a name the model refuses; or a database error.
    pub async fn create_category(
        &self,
        category: NewCategoryDto,
    ) -> Result<CategoryDto, StoreError> {
        let new = NewCategory {
            name: category.name,
            kind: category.kind.into(),
            parent_id: scalar::optional_id("category.parent_id", category.parent_id.as_ref())?,
        };
        let store = self.device();
        let written = blocking("add a category", move || store.create_category(&new)).await?;
        category_out(&written)
    }

    /// Renames a category.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a category that does not exist, [`StoreError::Invalid`]
    /// for a name the model refuses, or a database error.
    pub async fn rename_category(
        &self,
        category_id: String,
        name: String,
    ) -> Result<CategoryDto, StoreError> {
        let id: CategoryId = scalar::id("category_id", &category_id)?;
        let store = self.device();
        let renamed = blocking("rename a category", move || {
            store.rename_category(id, &name)
        })
        .await?;
        category_out(&renamed)
    }

    /// Deletes a category, moving its rows, regular payments and rules to `move_to`, or to
    /// no category (its rules then go).
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a category or target that does not exist,
    /// [`StoreError::Invalid`] for a target that is itself or of the other kind, or a
    /// category with subcategories or a budget; or a database error.
    pub async fn delete_category(
        &self,
        category_id: String,
        move_to: Option<String>,
    ) -> Result<(), StoreError> {
        let id: CategoryId = scalar::id("category_id", &category_id)?;
        let target = scalar::optional_id("move_to", move_to.as_ref())?;
        let store = self.device();
        blocking("delete a category", move || {
            store.delete_category(id, target)
        })
        .await
    }

    /// Files every row in `transaction_ids` under `category_id`, or under none, and learns
    /// `remember` as a rule for future rows. Returns how many rows changed.
    ///
    /// # Errors
    /// [`StoreError::Value`] for an id that is not a UUID, [`StoreError::Invalid`] for a
    /// filing the store refuses, [`StoreError::NotFound`] for a row or category that does
    /// not exist, or a database error. One bad row refuses the whole filing.
    pub async fn file_many(
        &self,
        transaction_ids: Vec<String>,
        category_id: Option<String>,
        remember: Option<LessonDto>,
    ) -> Result<u32, StoreError> {
        let ids = transaction_ids
            .iter()
            .map(|id| scalar::id("transaction_ids", id))
            .collect::<Result<Vec<TxId>, BridgeError>>()?;
        let category = scalar::optional_id("category_id", category_id.as_ref())?;
        let lesson = remember.map(|lesson| Lesson {
            matched_field: lesson.matched_field.into(),
            pattern: lesson.pattern,
        });
        let store = self.device();
        let changed = blocking("file transactions", move || {
            store.file_many(&ids, category, lesson.as_ref())
        })
        .await?;
        Ok(u32::try_from(changed).unwrap_or(u32::MAX))
    }

    /// Every live row filed under no category, oldest first, transfers left out.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the query fails, or [`StoreError::UnreadableRow`].
    pub async fn uncategorised(&self) -> Result<Vec<TransactionDto>, StoreError> {
        let store = self.device();
        let rows = blocking("list uncategorised transactions", move || {
            store.uncategorised()
        })
        .await?;
        rows.iter().map(transaction_out).collect()
    }
}
