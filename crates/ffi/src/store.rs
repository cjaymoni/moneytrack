//! The one handle that crosses, and the calls that go through it.
//!
//! Everywhere else in this crate, values cross and nothing else. Here an app opens a
//! [`Store`], holds it for as long as the process lives, and passes owned values across
//! every call it makes on it. What it never sees is a connection, a statement, a cursor or
//! a row: those stay in `mt-store`, which is the point of putting the database there.
//!
//! ## Why every call that touches the database is async
//!
//! SQLite is fast, a handset's ledger is small, and most of these calls would return before
//! a frame was due. Most is not all — a first sync, an import of a year of statements, a
//! query behind a cold screen — and a UI that blocks its main thread for the slow case is a
//! UI that janks for everyone to spare the author an `await`. So the work runs on a
//! blocking pool and the result comes back as `await` in Swift and `suspend` in Kotlin. The
//! few calls that only read a number held in memory stay synchronous, because making them
//! async would be noise.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mt_core::ids::TransferId;
use mt_core::ids::{AccountId, CategoryId, TxId};
use mt_core::model::{Account, Category, Transaction};
use mt_store::{
    NewAccount, NewTransaction, NewTransfer, Store as DeviceStore, StoreError as DeviceError,
    TransactionEdit,
};

use crate::api::{AccountBalanceDto, CategorisationDto, categorisation_out};
use crate::dto::{AccountDto, CategoryDto, TransactionDto};
use crate::enums::{AccountKind, BalanceBasis, Direction, TxSource, TxStatus};
use crate::error::BridgeError;
use crate::scalar::{self, MoneyDto};

/// What the store refuses, or could not do.
///
/// A mirror of `mt_store::StoreError`, for the same reason [`crate::enums`] mirrors the
/// core's enums: an app gets a Swift `enum` and a Kotlin sealed class it can switch on, and
/// a variant added below is a compile error on both sides rather than a silent default.
///
/// [`StoreError::Value`] is the one variant that flattens rather than mirrors. A value that
/// will not convert carries a [`BridgeError`], which names the field — and that name is
/// what a developer needs. An app has nothing to do with the distinction between a
/// malformed id and a malformed date except show it and log it, so it crosses as the
/// message rather than as a second error enum nested inside this one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum StoreError {
    /// A value handed to the store will not convert. The message names the field.
    #[error("{reason}")]
    Value {
        /// What was wrong, from [`BridgeError`].
        reason: String,
    },

    /// The database file would not open, or a statement would not run.
    #[error("{operation} failed: {reason}")]
    Database {
        /// What was being attempted.
        operation: String,
        /// What SQLite said.
        reason: String,
    },

    /// The key is not the length the cipher wants.
    #[error("the database key must be {expected} bytes, not {supplied}")]
    KeyLength {
        /// Bytes wanted.
        expected: u32,
        /// Bytes supplied.
        supplied: u32,
    },

    /// The file exists and will not decrypt under this key.
    #[error("the database could not be read: wrong key, or not a database")]
    Unreadable,

    /// The file was written by a newer build than this one.
    #[error("the database is at schema {found}, and this build knows {known}")]
    SchemaTooNew {
        /// What the file says.
        found: i64,
        /// What this build can run.
        known: i64,
    },

    /// A row that is in the database and will not read back into a value.
    #[error("{entity} {id}: column {column} does not read back: {reason}")]
    UnreadableRow {
        /// Which table.
        entity: String,
        /// Which row.
        id: String,
        /// Which column.
        column: String,
        /// What is wrong with it.
        reason: String,
    },

    /// A row that does not satisfy the model's own rules.
    #[error("{entity} is not valid: {reason}")]
    Invalid {
        /// Which table.
        entity: String,
        /// What the core said.
        reason: String,
    },

    /// A row the call needed is not there.
    #[error("no {entity} with id {id}")]
    NotFound {
        /// Which table.
        entity: String,
        /// The id looked for.
        id: String,
    },

    /// A rule refused what the rows add up to.
    #[error("{rule} failed: {reason}")]
    Rule {
        /// Which rule.
        rule: String,
        /// What the core said.
        reason: String,
    },

    /// A row from another device points at one this device does not have yet; applied
    /// again after the other devices' changes, it may go through.
    #[error("{entity} is waiting: {reason}")]
    Waiting {
        /// Which table.
        entity: String,
        /// Which row, and what it points at.
        reason: String,
    },

    /// Two devices made rows that cannot both stand, or an edit was made over a row that
    /// changed after it was opened; a person settles it.
    #[error("{entity} conflicts: {reason}")]
    Conflict {
        /// Which table.
        entity: String,
        /// Which rows, and why they cannot both stand.
        reason: String,
    },

    /// Restoring the backup would send the members of the shared ledger this device is in
    /// rows they may never have had: another device's unsent rows, or, from a backup taken
    /// outside this ledger, every row this device wrote. Nothing was written: tell the person how many, and
    /// call `restore_sharing_unsent` if they agree.
    #[error("restoring would send this shared ledger {} its members may never have had", rows_text(*.rows))]
    WouldShare {
        /// How many rows would go out.
        rows: u32,
    },

    /// A restore went through, but telling the screens failed: the ledger is the backup's,
    /// and screens already open may still show the old one until they read it again.
    #[error("the backup was restored, but the screens were not told: {reason}")]
    RestoredNotShown {
        /// Why telling them failed.
        reason: String,
    },

    /// The database lock was left poisoned by a thread that failed holding it.
    #[error("the database lock is poisoned: a thread failed while holding it")]
    LockPoisoned,

    /// The ledger was closed; nothing more can be read or written through this handle.
    #[error("the ledger is closed")]
    Closed,

    /// The thread the work was handed to did not come back.
    ///
    /// Reachable only if a database call panics, which is a bug in this crate rather than
    /// anything an app did. Reported rather than retried: the connection's state is unknown
    /// at that point, and quietly running the call again could write the row twice.
    #[error("{operation} did not finish: the database thread failed")]
    Interrupted {
        /// What was being attempted.
        operation: String,
    },
}

impl From<BridgeError> for StoreError {
    fn from(error: BridgeError) -> Self {
        Self::Value {
            reason: error.to_string(),
        }
    }
}

impl From<DeviceError> for StoreError {
    fn from(error: DeviceError) -> Self {
        match error {
            DeviceError::Database { operation, reason } => Self::Database { operation, reason },
            // Widened to u32 at the boundary: a `usize` is 32 bits on one Android ABI and
            // 64 on the others, and a type whose width depends on the handset is not a
            // thing to publish.
            DeviceError::KeyLength { expected, supplied } => Self::KeyLength {
                expected: u32::try_from(expected).unwrap_or(u32::MAX),
                supplied: u32::try_from(supplied).unwrap_or(u32::MAX),
            },
            DeviceError::Unreadable => Self::Unreadable,
            DeviceError::SchemaTooNew { found, known } => Self::SchemaTooNew { found, known },
            DeviceError::UnreadableRow {
                entity,
                id,
                column,
                reason,
            } => Self::UnreadableRow {
                entity: entity.to_owned(),
                id,
                column: column.to_owned(),
                reason,
            },
            DeviceError::Invalid { entity, reason } => Self::Invalid {
                entity: entity.to_owned(),
                reason,
            },
            DeviceError::NotFound { entity, id } => Self::NotFound {
                entity: entity.to_owned(),
                id,
            },
            DeviceError::Rule { rule, reason } => Self::Rule {
                rule: rule.to_owned(),
                reason,
            },
            DeviceError::Waiting { entity, reason } => Self::Waiting {
                entity: entity.to_owned(),
                reason,
            },
            DeviceError::Conflict { entity, reason } => Self::Conflict {
                entity: entity.to_owned(),
                reason,
            },
            DeviceError::WouldShare { rows } => Self::WouldShare {
                rows: u32::try_from(rows).unwrap_or(u32::MAX),
            },
            DeviceError::RestoredNotShown { reason } => Self::RestoredNotShown { reason },
            DeviceError::LockPoisoned => Self::LockPoisoned,
            DeviceError::Closed => Self::Closed,
        }
    }
}

/// A table a write touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ChangedTable {
    /// `accounts`.
    Accounts,
    /// `transactions`.
    Transactions,
    /// `categories`.
    Categories,
    /// `category_rules`.
    CategoryRules,
    /// `recurring`.
    Recurring,
    /// `budgets`.
    Budgets,
    /// `inbox_items`.
    InboxItems,
}

impl From<mt_store::Table> for ChangedTable {
    fn from(table: mt_store::Table) -> Self {
        match table {
            mt_store::Table::Accounts => Self::Accounts,
            mt_store::Table::Transactions => Self::Transactions,
            mt_store::Table::Categories => Self::Categories,
            mt_store::Table::CategoryRules => Self::CategoryRules,
            mt_store::Table::Recurring => Self::Recurring,
            mt_store::Table::Budgets => Self::Budgets,
            mt_store::Table::InboxItems => Self::InboxItems,
        }
    }
}

/// One committed write.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ChangeDto {
    /// Strictly increasing. A gap means a change arrived while nobody was listening.
    pub revision: u64,
    /// The tables it touched.
    pub tables: Vec<ChangedTable>,
}

/// Someone listening for writes.
///
/// This is what replaces drift's live queries: an app implements it, wraps it in an
/// `AsyncStream` or a `Flow`, and re-runs the queries behind the screens the change
/// touched. The call arrives on the thread that committed the write, so an implementation
/// does the smallest possible thing and hands off.
#[uniffi::export(with_foreign)]
pub trait ChangeObserver: Send + Sync {
    /// A write has committed, and a query run now will see it.
    fn changed(&self, change: ChangeDto);
}

/// Passes a store change out to a foreign observer.
struct Relay(Arc<dyn ChangeObserver>);

impl mt_store::ChangeObserver for Relay {
    fn changed(&self, change: &mt_store::Change) {
        self.0.changed(ChangeDto {
            revision: change.revision,
            tables: change.tables.iter().copied().map(Into::into).collect(),
        });
    }
}

/// What a caller supplies to open an account.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NewAccountDto {
    /// What the user calls it.
    pub name: String,
    /// Cash, mobile money, bank or card.
    pub kind: AccountKind,
    /// ISO 4217 code.
    pub currency: String,
    /// What it held before any transaction.
    pub opening_balance: MoneyDto,
}

impl NewAccountDto {
    /// Converts and validates.
    fn to_core(&self) -> Result<NewAccount, BridgeError> {
        Ok(NewAccount {
            name: self.name.clone(),
            kind: self.kind.into(),
            currency: scalar::currency("account.currency", &self.currency)?,
            opening_balance: self.opening_balance.parse("account.opening_balance")?,
        })
    }
}

/// What a caller supplies to record a transaction.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NewTransactionDto {
    /// The account it moves.
    pub account_id: String,
    /// In or out, from that account's point of view.
    pub direction: Direction,
    /// Always positive; `direction` carries the sign.
    pub amount: MoneyDto,
    /// When it happened, or is expected to. RFC 3339.
    pub booked_at: String,
    /// The category, absent for uncategorised.
    pub category_id: Option<String>,
    /// What it was.
    pub label: String,
    /// Merchant, sender or recipient.
    pub counterparty: Option<String>,
    /// Free text.
    pub note: Option<String>,
    /// Pending or confirmed.
    pub status: TxStatus,
    /// Where the row came from.
    pub source: TxSource,
}

impl NewTransactionDto {
    /// Converts and validates.
    fn to_core(&self) -> Result<NewTransaction, BridgeError> {
        Ok(NewTransaction {
            account_id: scalar::id("transaction.account_id", &self.account_id)?,
            direction: self.direction.into(),
            amount: self.amount.parse("transaction.amount")?,
            booked_at: scalar::instant("transaction.booked_at", &self.booked_at)?,
            category_id: scalar::optional_id("transaction.category_id", self.category_id.as_ref())?,
            label: self.label.clone(),
            counterparty: self.counterparty.clone(),
            note: self.note.clone(),
            status: self.status.into(),
            source: self.source.into(),
        })
    }
}

/// What a caller supplies to change a row already written. The account stays the row's own:
/// money is not moved from one account to another by editing.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TransactionEditDto {
    /// In or out, from the account's point of view.
    pub direction: Direction,
    /// Always positive, in the account's currency.
    pub amount: MoneyDto,
    /// When it happened, or is expected to. RFC 3339.
    pub booked_at: String,
    /// The category, absent for uncategorised.
    pub category_id: Option<String>,
    /// What it was.
    pub label: String,
    /// Merchant, sender or recipient.
    pub counterparty: Option<String>,
    /// Free text.
    pub note: Option<String>,
    /// Pending or confirmed.
    pub status: TxStatus,
    /// The row's `sync.updated_at` as it was read when the person opened it, RFC 3339; or
    /// absent to write regardless. With it, an edit over a row that changed meanwhile, on
    /// this device or by sync, is refused instead of putting back what that change took out.
    pub expected_updated_at: Option<String>,
}

impl TransactionEditDto {
    /// Converts and validates.
    fn to_core(&self) -> Result<TransactionEdit, BridgeError> {
        Ok(TransactionEdit {
            direction: self.direction.into(),
            amount: self.amount.parse("edit.amount")?,
            booked_at: scalar::instant("edit.booked_at", &self.booked_at)?,
            category_id: scalar::optional_id("edit.category_id", self.category_id.as_ref())?,
            label: self.label.clone(),
            counterparty: self.counterparty.clone(),
            note: self.note.clone(),
            status: self.status.into(),
            expected_updated_at: scalar::optional_instant(
                "edit.expected_updated_at",
                self.expected_updated_at.as_ref(),
            )?,
        })
    }
}

/// What a caller supplies to move money between two of their own accounts.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NewTransferDto {
    /// The account the money leaves.
    pub from_account_id: String,
    /// The account it arrives in, in the same currency.
    pub to_account_id: String,
    /// Always positive.
    pub amount: MoneyDto,
    /// When it happened, or is expected to. RFC 3339.
    pub booked_at: String,
    /// What it was.
    pub label: String,
    /// Free text.
    pub note: Option<String>,
    /// Pending for a planned move, confirmed for one already made.
    pub status: TxStatus,
}

impl NewTransferDto {
    /// Converts and validates.
    fn to_core(&self) -> Result<NewTransfer, BridgeError> {
        Ok(NewTransfer {
            from: scalar::id("transfer.from_account_id", &self.from_account_id)?,
            to: scalar::id("transfer.to_account_id", &self.to_account_id)?,
            amount: self.amount.parse("transfer.amount")?,
            booked_at: scalar::instant("transfer.booked_at", &self.booked_at)?,
            label: self.label.clone(),
            note: self.note.clone(),
            status: self.status.into(),
        })
    }
}

/// One person's ledger, open.
#[derive(Debug, uniffi::Object)]
pub struct Store {
    inner: Arc<DeviceStore>,
    /// Held by every call that reads or rewrites the shared ledger's state as a whole — a
    /// sync, a join, a leave, a restore — so none runs while another is half done. A sync
    /// that saved its positions after a restore or a leave would put back what they
    /// forgot.
    sharing: Arc<Mutex<()>>,
}

/// Opens or creates the database at `path`, encrypted under `key`.
///
/// The key is a raw 256-bit key, not a passphrase: the app generates it once, keeps it in
/// the Keychain or the Android Keystore behind device authentication, and hands over the
/// bytes. Rust never touches the secure enclave and never stores the key.
///
/// # Errors
/// [`StoreError::KeyLength`] for a key of the wrong size, [`StoreError::Unreadable`] if the
/// file will not decrypt under this key, [`StoreError::SchemaTooNew`] for a file from a
/// later build, or [`StoreError::Database`] if the file will not open.
#[uniffi::export(async_runtime = "tokio")]
pub async fn open_store(path: String, key: Vec<u8>) -> Result<Arc<Store>, StoreError> {
    let inner = blocking("open the store", move || {
        DeviceStore::open(Path::new(&path), &key).map(Arc::new)
    })
    .await?;
    Ok(Arc::new(Store::over(inner)))
}

impl Store {
    /// The device store underneath, for the other modules that add calls to this handle.
    pub(crate) fn device(&self) -> Arc<DeviceStore> {
        Arc::clone(&self.inner)
    }

    /// The handle over an open device store.
    pub(crate) fn over(inner: Arc<DeviceStore>) -> Self {
        Self {
            inner,
            sharing: Arc::new(Mutex::new(())),
        }
    }

    /// The lock every call on the shared ledger's state holds; see [`Store`].
    pub(crate) fn sharing_lock(&self) -> Arc<Mutex<()>> {
        Arc::clone(&self.sharing)
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl Store {
    /// Closes the ledger's file once the call running now has finished; every later call is
    /// refused with [`StoreError::Closed`]. Closing twice is fine.
    ///
    /// Not the handle's own `close` (which only lets go of this handle while running calls
    /// keep the file open): call this first, before deleting the file.
    ///
    /// # Errors
    /// [`StoreError::LockPoisoned`], or [`StoreError::Database`] if SQLite will not close it.
    pub async fn close_ledger(&self) -> Result<(), StoreError> {
        let store = Arc::clone(&self.inner);
        blocking("close the ledger", move || store.close()).await
    }

    /// This installation's id, as carried on every row it writes.
    ///
    /// Synchronous: it was read once when the store opened and has not changed since.
    #[must_use]
    pub fn device_id(&self) -> String {
        self.inner.device_id().to_string()
    }

    /// The revision of the last committed write, or 0 before any.
    ///
    /// Synchronous: it is a counter in memory. A screen that has just been told about a
    /// change can compare it against the one it last rendered.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.inner.revision()
    }

    /// Registers an observer and returns the handle that removes it.
    ///
    /// # Errors
    /// [`StoreError::LockPoisoned`].
    pub fn subscribe(&self, observer: Arc<dyn ChangeObserver>) -> Result<u64, StoreError> {
        self.inner
            .subscribe(Arc::new(Relay(observer)))
            .map(|id| id.as_u64())
            .map_err(Into::into)
    }

    /// Removes an observer. Removing one that is already gone is not an error.
    ///
    /// # Errors
    /// [`StoreError::LockPoisoned`].
    pub fn unsubscribe(&self, subscription: u64) -> Result<(), StoreError> {
        self.inner
            .unsubscribe(mt_store::SubscriptionId::from_u64(subscription))
            .map_err(Into::into)
    }

    /// Opens an account and returns the row as written.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a value that will not convert, [`StoreError::Invalid`] for
    /// a row the model refuses, or [`StoreError::Database`] if the insert fails.
    pub async fn create_account(&self, account: NewAccountDto) -> Result<AccountDto, StoreError> {
        let new = account.to_core()?;
        let store = Arc::clone(&self.inner);
        let written = blocking("create an account", move || store.create_account(&new)).await?;
        account_out(&written)
    }

    /// Every account that has not been deleted, in display order.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the query fails, or [`StoreError::UnreadableRow`] for a
    /// row that will not read back.
    pub async fn accounts(&self) -> Result<Vec<AccountDto>, StoreError> {
        let store = Arc::clone(&self.inner);
        let rows = blocking("list accounts", move || store.accounts()).await?;
        rows.iter().map(account_out).collect()
    }

    /// Writes a transaction and returns the row as written.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a value that will not convert, [`StoreError::NotFound`] if
    /// the account does not exist, [`StoreError::Invalid`] for a currency that does not
    /// match the account or a row the model refuses, or [`StoreError::Database`].
    pub async fn record_transaction(
        &self,
        transaction: NewTransactionDto,
    ) -> Result<TransactionDto, StoreError> {
        let new = transaction.to_core()?;
        let store = Arc::clone(&self.inner);
        let written = blocking("record a transaction", move || {
            store.record_transaction(&new)
        })
        .await?;
        transaction_out(&written)
    }

    /// Changes a row already written and returns it as it now stands. Its account, source
    /// and id stay as they were.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a value that will not convert, [`StoreError::NotFound`] if
    /// the row or the category does not exist, [`StoreError::Invalid`] for one side of a
    /// transfer, a balance correction, a currency that does not match the account, a
    /// category of the other kind or a row the model refuses; [`StoreError::Conflict`] for a
    /// row that changed since `expected_updated_at`; or [`StoreError::Database`].
    pub async fn edit_transaction(
        &self,
        transaction_id: String,
        edit: TransactionEditDto,
    ) -> Result<TransactionDto, StoreError> {
        let id: TxId = scalar::id("transaction_id", &transaction_id)?;
        let change = edit.to_core()?;
        let store = Arc::clone(&self.inner);
        let edited = blocking("edit a transaction", move || {
            store.edit_transaction(id, &change)
        })
        .await?;
        transaction_out(&edited)
    }

    /// Moves money between two of the person's own accounts: writes both sides at once and
    /// returns them, the side leaving first.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a value that will not convert, [`StoreError::NotFound`] if
    /// either account does not exist, [`StoreError::Invalid`] for the same account twice, an
    /// amount that is not above zero or accounts in different currencies, or
    /// [`StoreError::Database`]; neither side is kept when one is refused.
    pub async fn record_transfer(
        &self,
        transfer: NewTransferDto,
    ) -> Result<Vec<TransactionDto>, StoreError> {
        let new = transfer.to_core()?;
        let store = Arc::clone(&self.inner);
        let legs = blocking("record a transfer", move || store.record_transfer(&new)).await?;
        legs.iter().map(transaction_out).collect()
    }

    /// Removes both sides of a transfer.
    ///
    /// # Errors
    /// [`StoreError::Value`] for an id that will not parse, [`StoreError::NotFound`] if no
    /// live side carries it, or [`StoreError::Database`].
    pub async fn delete_transfer(&self, transfer_id: String) -> Result<(), StoreError> {
        let id: TransferId = scalar::id("transfer_id", &transfer_id)?;
        let store = Arc::clone(&self.inner);
        blocking("delete a transfer", move || store.delete_transfer(id)).await
    }

    /// Marks both sides of a planned transfer as having happened.
    ///
    /// # Errors
    /// As [`Store::delete_transfer`].
    pub async fn settle_transfer(&self, transfer_id: String) -> Result<(), StoreError> {
        let id: TransferId = scalar::id("transfer_id", &transfer_id)?;
        let store = Arc::clone(&self.inner);
        blocking("settle a transfer", move || store.settle_transfer(id)).await
    }

    /// Gives a new ledger its starting categories, once. Returns whether it wrote any.
    ///
    /// Safe to call on every open: a ledger that has ever had a category is left alone,
    /// so a person who deleted the starters does not get them back.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the inserts fail; none of them is kept if one does.
    pub async fn seed_categories(&self) -> Result<bool, StoreError> {
        let store = Arc::clone(&self.inner);
        blocking("seed categories", move || store.seed_categories()).await
    }

    /// Every category that has not been deleted, in display order.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the query fails, or [`StoreError::UnreadableRow`].
    pub async fn categories(&self) -> Result<Vec<CategoryDto>, StoreError> {
        let store = Arc::clone(&self.inner);
        let rows = blocking("list categories", move || store.categories()).await?;
        rows.iter().map(category_out).collect()
    }

    /// Files a row under a category, or under none when `category_id` is absent, and
    /// returns the row as it now stands.
    ///
    /// # Errors
    /// [`StoreError::Value`] for an id that is not a UUID, [`StoreError::NotFound`] if the
    /// row or the category does not exist, [`StoreError::Invalid`] for a transfer leg, or
    /// [`StoreError::Database`].
    pub async fn set_category(
        &self,
        transaction_id: String,
        category_id: Option<String>,
    ) -> Result<TransactionDto, StoreError> {
        let id: TxId = scalar::id("transaction_id", &transaction_id)?;
        let category: Option<CategoryId> =
            scalar::optional_id("category_id", category_id.as_ref())?;
        let store = Arc::clone(&self.inner);
        let filed = blocking("file a transaction", move || {
            store.set_category(id, category)
        })
        .await?;
        transaction_out(&filed)
    }

    /// Proposes a category for a row being typed: rules first, then the person's most
    /// recent row with the same counterparty or label. Only a category of the kind
    /// `direction` wants is proposed; otherwise the verdict is unmatched. Nothing is written.
    ///
    /// Rules that would not compile come back in `skipped_rules` rather than being dropped
    /// quietly.
    ///
    /// # Errors
    /// [`StoreError::Database`] if a query fails, or [`StoreError::UnreadableRow`].
    pub async fn suggest_category(
        &self,
        label: String,
        counterparty: Option<String>,
        direction: Direction,
    ) -> Result<CategorisationDto, StoreError> {
        let store = Arc::clone(&self.inner);
        let suggestion = blocking("suggest a category", move || {
            store.suggest_category(&label, counterparty.as_deref(), direction.into())
        })
        .await?;
        Ok(categorisation_out(
            &suggestion.verdict,
            suggestion.skipped_rules,
        ))
    }

    /// One live row by id.
    ///
    /// # Errors
    /// [`StoreError::Value`] for an id that is not a UUID, [`StoreError::NotFound`] if no live
    /// row has it, [`StoreError::Database`], or [`StoreError::UnreadableRow`].
    pub async fn transaction(&self, transaction_id: String) -> Result<TransactionDto, StoreError> {
        let id: TxId = scalar::id("transaction_id", &transaction_id)?;
        let store = Arc::clone(&self.inner);
        let row = blocking("read a transaction", move || store.transaction(id)).await?;
        transaction_out(&row)
    }

    /// Every live row in one account, oldest first.
    ///
    /// Pending rows included: the basis a balance is asked on decides what counts, and a
    /// query that dropped them here would make the outlook impossible to ask for.
    ///
    /// # Errors
    /// As [`Store::accounts`], plus [`StoreError::Value`] for an unreadable id.
    pub async fn transactions_for_account(
        &self,
        account_id: String,
    ) -> Result<Vec<TransactionDto>, StoreError> {
        let id: AccountId = scalar::id("account_id", &account_id)?;
        let store = Arc::clone(&self.inner);
        let rows = blocking("list transactions", move || {
            store.transactions_for_account(id)
        })
        .await?;
        rows.iter().map(transaction_out).collect()
    }

    /// What one account holds.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] if there is no such account, [`StoreError::Rule`] if the
    /// rows will not walk, or [`StoreError::Database`].
    pub async fn account_balance(
        &self,
        account_id: String,
        basis: BalanceBasis,
    ) -> Result<MoneyDto, StoreError> {
        let id: AccountId = scalar::id("account_id", &account_id)?;
        let store = Arc::clone(&self.inner);
        let balance = blocking("walk a balance", move || {
            store.account_balance(id, basis.into())
        })
        .await?;
        Ok(balance.into())
    }

    /// What every account holds, in one pass over the rows.
    ///
    /// # Errors
    /// As [`Store::account_balance`].
    pub async fn account_balances(
        &self,
        basis: BalanceBasis,
    ) -> Result<Vec<AccountBalanceDto>, StoreError> {
        let store = Arc::clone(&self.inner);
        let balances = blocking("walk every balance", move || {
            store.account_balances(basis.into())
        })
        .await?;
        Ok(balances
            .into_iter()
            .map(|(id, balance)| AccountBalanceDto {
                account_id: id.to_string(),
                balance: balance.into(),
            })
            .collect())
    }
}

/// Runs a database call on the blocking pool.
///
/// `async_runtime = "tokio"` above is what puts a Tokio context around the future the
/// foreign side is polling, which is what makes this legal from a call that started in
/// Swift or Kotlin.
pub(crate) async fn blocking<T, F>(operation: &'static str, work: F) -> Result<T, StoreError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, DeviceError> + Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result.map_err(Into::into),
        Err(_) => Err(StoreError::Interrupted {
            operation: operation.to_owned(),
        }),
    }
}

/// Takes the shared-ledger lock from [`Store::sharing_lock`], on the blocking pool.
///
/// The lock guards no data, only the order of calls, so a call that panicked while holding
/// it leaves nothing half written behind it: the next call goes ahead rather than every
/// sync, leave and restore failing until the app restarts.
pub(crate) fn hold(lock: &Mutex<()>) -> MutexGuard<'_, ()> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Renders an account row outward.
pub(crate) fn account_out(account: &Account) -> Result<AccountDto, StoreError> {
    AccountDto::from_core(account).map_err(Into::into)
}

/// Renders a category row outward.
pub(crate) fn category_out(category: &Category) -> Result<CategoryDto, StoreError> {
    CategoryDto::from_core(category).map_err(Into::into)
}

/// Renders a transaction row outward.
pub(crate) fn transaction_out(transaction: &Transaction) -> Result<TransactionDto, StoreError> {
    TransactionDto::from_core(transaction).map_err(Into::into)
}

/// "1 row" or "3 rows", for [`StoreError::WouldShare`].
fn rows_text(rows: u32) -> String {
    if rows == 1 {
        "1 row".to_owned()
    } else {
        format!("{rows} rows")
    }
}
