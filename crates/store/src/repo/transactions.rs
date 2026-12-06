//! Transactions: the row everything else is derived from.

use mt_core::enums::{Direction, TxSource, TxStatus};
use mt_core::ids::{AccountId, CategoryId, TransferId, TxId};
use mt_core::ledger::{self, BalanceBasis};
use mt_core::model::{SyncMeta, Transaction, validate_transfer_pair};
use mt_core::money::Money;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::change::Table;
use crate::error::StoreError;
use crate::open::Store;
use crate::repo::{accounts, categories};
use crate::sql::{self, Reader};

/// The table, for error messages.
const ENTITY: &str = "transaction";

/// What a caller supplies to record a transaction.
///
/// `booked_at` is the caller's, not the clock's: a row typed in this evening for yesterday's
/// trotro fare is booked yesterday, and a future-dated pending row is the forecast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTransaction {
    /// The account it moves.
    pub account_id: AccountId,
    /// In or out, from that account's point of view.
    pub direction: Direction,
    /// Always positive; `direction` carries the sign. Must be in the account's currency.
    pub amount: Money,
    /// When it happened, or is expected to.
    pub booked_at: OffsetDateTime,
    /// The category, absent for uncategorised.
    pub category_id: Option<CategoryId>,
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

/// What a caller supplies to move money between two of their own accounts.
///
/// One amount, one moment, one label for both sides. A move between currencies is two
/// separate rows, recorded as money out and money in, since no rate is kept to join them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTransfer {
    /// The account the money leaves.
    pub from: AccountId,
    /// The account it arrives in.
    pub to: AccountId,
    /// Always positive, in both accounts' currency.
    pub amount: Money,
    /// When it happened, or is expected to.
    pub booked_at: OffsetDateTime,
    /// What it was, on both sides.
    pub label: String,
    /// Free text, on both sides.
    pub note: Option<String>,
    /// Pending or confirmed: a planned move is planned on both sides.
    pub status: TxStatus,
}

/// What a person can change about a row they already have: everything they typed, but not
/// the account it is in. Moving a row to another account is deleting it and recording it
/// there, since its currency, balance walk and counts all belong to the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionEdit {
    /// In or out, from the account's point of view.
    pub direction: Direction,
    /// Always positive; must be in the account's currency.
    pub amount: Money,
    /// When it happened, or is expected to.
    pub booked_at: OffsetDateTime,
    /// The category, absent for uncategorised. Must be of the direction's kind.
    pub category_id: Option<CategoryId>,
    /// What it was.
    pub label: String,
    /// Merchant, sender or recipient.
    pub counterparty: Option<String>,
    /// Free text.
    pub note: Option<String>,
    /// Pending or confirmed.
    pub status: TxStatus,
    /// The row's `updated_at` when the person opened it, or `None` to write regardless. With
    /// it, an edit made over a row that changed meanwhile, here or by sync, is refused rather
    /// than quietly putting back what the other change took out.
    pub expected_updated_at: Option<OffsetDateTime>,
}

/// What correcting an account to a count found, and the row it wrote, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reconciled {
    /// What the ledger said the account held at the moment of the count.
    pub ledger: Money,
    /// What was counted.
    pub counted: Money,
    /// The correcting row; `None` when the count agreed.
    pub adjustment: Option<Transaction>,
}

impl Store {
    /// Writes a transaction and returns the row as written.
    ///
    /// The amount has to be in the account's own currency. The schema says so too, through
    /// the composite foreign key on `(account_id, currency)`, but a caller deserves to be
    /// told which two currencies disagreed rather than that a constraint failed.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] if the account or the category does not exist,
    /// [`StoreError::Invalid`] for a currency that does not match, a category of the other
    /// kind, or a row the model refuses, or [`StoreError::Database`] if the insert fails.
    pub fn record_transaction(&self, new: &NewTransaction) -> Result<Transaction, StoreError> {
        let connection = self.connection()?;
        let transaction = self.write_new(&connection, new, None, None)?;
        // Published after the lock is released, so an observer may query the store from
        // inside the notification without deadlocking against itself.
        drop(connection);
        self.published(&[Table::Transactions])?;
        Ok(transaction)
    }

    /// Checks and writes one new row on a connection the caller already holds.
    ///
    /// The account is read and the row written under that one lock. Two would be a
    /// check-then-act: the account could be archived, or its currency changed, between the
    /// check passing and the insert landing.
    ///
    /// `counted` is the count an adjustment records, and `None` for any other row; the
    /// model refuses either one in the wrong place. `transfer_id` is the pair a transfer leg
    /// belongs to, and `None` for any other row.
    fn write_new(
        &self,
        connection: &rusqlite::Connection,
        new: &NewTransaction,
        counted: Option<Money>,
        transfer_id: Option<TransferId>,
    ) -> Result<Transaction, StoreError> {
        let transaction = self.build_new(connection, new, counted, transfer_id)?;
        transaction
            .validate()
            .map_err(|reason| StoreError::invalid(ENTITY, &reason))?;
        insert(connection, &transaction)?;
        Ok(transaction)
    }

    /// Checks a new row against its account and category and builds it, unwritten.
    fn build_new(
        &self,
        connection: &rusqlite::Connection,
        new: &NewTransaction,
        counted: Option<Money>,
        transfer_id: Option<TransferId>,
    ) -> Result<Transaction, StoreError> {
        let account = accounts::one(connection, new.account_id)?;
        if new.amount.currency() != account.currency {
            return Err(StoreError::Invalid {
                entity: ENTITY,
                reason: format!(
                    "the amount is in {} and the account holds {}",
                    new.amount.currency().code(),
                    account.currency.code()
                ),
            });
        }
        // Read under the same lock as the insert: a category deleted in between would leave
        // the row filed under nothing, which the foreign key would quietly allow.
        if let Some(category) = new.category_id {
            categories::require(connection, category, new.direction)?;
        }

        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let transaction = Transaction {
            id: TxId::from(Uuid::now_v7()),
            account_id: new.account_id,
            direction: new.direction,
            amount: new.amount,
            booked_at: sql::to_stored_precision(ENTITY, new.booked_at)?,
            category_id: new.category_id,
            label: new.label.clone(),
            counterparty: new.counterparty.clone(),
            note: new.note.clone(),
            status: new.status,
            source: new.source,
            source_ref: None,
            external_id: None,
            recurring_id: None,
            transfer_id,
            counted,
            sync: SyncMeta {
                created_at: now,
                updated_at: now,
                deleted_at: None,
                device_id: self.device_id(),
            },
        };
        Ok(transaction)
    }

    /// Corrects an account to what was counted in it at `at`, and says what that took.
    ///
    /// The ledger's figure is the account's confirmed balance at the moment of the count —
    /// planned rows are not what a count measures — read and corrected under one lock, so
    /// no row can land between the reading and the correction. A count that agrees writes
    /// nothing. A count that does not writes one confirmed adjustment row, in the direction
    /// that closes the gap, in the words every client uses.
    ///
    /// The row keeps the count. Its amount is the gap now, and is worked out again whenever
    /// a row lands before it — from this device or another — so it always closes the gap
    /// to what was counted, and a second count of the same wallet does not correct it
    /// twice.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] if the account does not exist, [`StoreError::Invalid`] for a
    /// count in another currency, [`StoreError::Rule`] if the rows will not walk or the
    /// difference overflows, or [`StoreError::Database`].
    pub fn reconcile(
        &self,
        account_id: AccountId,
        counted: Money,
        at: OffsetDateTime,
    ) -> Result<Reconciled, StoreError> {
        let connection = self.connection()?;
        let account = accounts::one(&connection, account_id)?;
        if counted.currency() != account.currency {
            return Err(StoreError::Invalid {
                entity: ENTITY,
                reason: format!(
                    "the count is in {} and the account holds {}",
                    counted.currency().code(),
                    account.currency.code()
                ),
            });
        }
        let rows = for_account(&connection, account_id)?;
        let walked = ledger::walk(&account, &rows, BalanceBasis::Confirmed).map_err(|reason| {
            StoreError::Rule {
                rule: "walk",
                reason: reason.to_string(),
            }
        })?;
        let fix = ledger::correction(&walked, counted, at).map_err(|reason| StoreError::Rule {
            rule: "correction",
            reason: reason.to_string(),
        })?;
        let ledger_figure = walked.balance_as_of(at);
        let Some(fix) = fix else {
            return Ok(Reconciled {
                ledger: ledger_figure,
                counted,
                adjustment: None,
            });
        };
        let adjustment = self.write_new(
            &connection,
            &NewTransaction {
                account_id,
                direction: fix.direction,
                amount: fix.amount,
                booked_at: at,
                category_id: None,
                label: fix.label(),
                counterparty: None,
                note: Some(fix.note()),
                status: TxStatus::Confirmed,
                source: TxSource::Adjustment,
            },
            Some(counted),
            None,
        )?;
        drop(connection);
        self.published(&[Table::Transactions])?;
        Ok(Reconciled {
            ledger: ledger_figure,
            counted,
            adjustment: Some(adjustment),
        })
    }

    /// Deletes a row, keeping a tombstone so the deletion can be undone, and so a later sync
    /// between a person's devices cannot bring it back.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] if the row does not exist, [`StoreError::Invalid`] for one
    /// leg of a transfer, which goes as a pair, or [`StoreError::Database`].
    pub fn delete_transaction(&self, id: TxId) -> Result<(), StoreError> {
        let connection = self.connection()?;
        let row = one(&connection, id)?;
        if row.transfer_id.is_some() {
            return Err(StoreError::Invalid {
                entity: ENTITY,
                reason: "a transfer between your own accounts is deleted as a pair, not one side"
                    .to_owned(),
            });
        }
        let now = sql::to_stored_precision(ENTITY, self.now())?.max(row.sync.updated_at);
        let stamped = sql::millis_from_instant(ENTITY, now)?;
        connection
            .execute(
                "UPDATE transactions SET deleted_at = ?2, updated_at = max(updated_at + 1, ?2), device_id = ?3, dirty = 1
                 WHERE id = ?1 AND deleted_at IS NULL",
                rusqlite::params![id.to_string(), stamped, self.device_id().to_string()],
            )
            .map_err(|error| StoreError::database("delete a transaction", &error))?;
        drop(connection);
        self.published(&[Table::Transactions])
    }

    /// Changes what a person typed about a row, and returns the row as it now stands.
    ///
    /// The row keeps its id, account, where it came from and its bank reference, so a
    /// statement imported again still knows it, and a payment from a series still says it
    /// was one. Read, checked and written under one lock, as [`Store::set_category`] is.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] if the row or the category does not exist;
    /// [`StoreError::Invalid`] for one side of a transfer (changed as a pair), a balance
    /// correction (undone and counted again, since its amount is worked out), an amount in
    /// another currency, a category of the other kind, a planned payment moved onto the exact
    /// moment another live payment of its series has, or a row the model refuses;
    /// [`StoreError::Conflict`] for a row that changed since `expected_updated_at`; or
    /// [`StoreError::Database`].
    pub fn edit_transaction(
        &self,
        id: TxId,
        edit: &TransactionEdit,
    ) -> Result<Transaction, StoreError> {
        let connection = self.connection()?;
        let row = one(&connection, id)?;
        let refuse = |reason: &str| StoreError::Invalid {
            entity: ENTITY,
            reason: reason.to_owned(),
        };
        if row.transfer_id.is_some() {
            return Err(refuse(
                "a transfer between your own accounts is changed as a pair, not one side",
            ));
        }
        if row.counted.is_some() || row.source == TxSource::Adjustment {
            return Err(refuse(
                "a balance correction is undone and counted again, not edited",
            ));
        }
        if let Some(expected) = edit.expected_updated_at {
            // Compared at the precision the store keeps, which is what the caller was given.
            if sql::to_stored_precision(ENTITY, expected)? != row.sync.updated_at {
                // A conflict, not a refusal: nothing about the edit is wrong, and the person
                // settles it by looking at the row as it now stands.
                return Err(StoreError::Conflict {
                    entity: ENTITY,
                    reason: "this entry changed since you opened it".to_owned(),
                });
            }
        }
        if edit.amount.currency() != row.amount.currency() {
            return Err(refuse(&format!(
                "the amount is in {} and the account holds {}",
                edit.amount.currency().code(),
                row.amount.currency().code()
            )));
        }
        if let Some(category) = edit.category_id {
            categories::require(&connection, category, edit.direction)?;
        }
        let booked_at = sql::to_stored_precision(ENTITY, edit.booked_at)?;
        if let Some(series) = row.recurring_id {
            // A series has one live payment per moment (`transactions_recurring_instance`);
            // the index would refuse the move with a constraint error, and the person deserves
            // to be told what clashed. Deleted rows are left out, as the index leaves them out.
            let clash: i64 = connection
                .query_row(
                    "SELECT count(*) FROM transactions
                     WHERE recurring_id = ?1 AND booked_at = ?2 AND id != ?3 AND deleted_at IS NULL",
                    rusqlite::params![
                        series.to_string(),
                        sql::millis_from_instant(ENTITY, booked_at)?,
                        id.to_string()
                    ],
                    |found| found.get(0),
                )
                .map_err(|error| {
                    StoreError::database("check a series for a payment that day", &error)
                })?;
            if clash > 0 {
                return Err(refuse(
                    "this repeating payment already has a payment at that moment",
                ));
            }
        }
        let edited = Transaction {
            direction: edit.direction,
            amount: edit.amount,
            booked_at,
            category_id: edit.category_id,
            label: edit.label.clone(),
            counterparty: edit.counterparty.clone(),
            note: edit.note.clone(),
            status: edit.status,
            ..row.clone()
        };
        edited
            .validate()
            .map_err(|reason| StoreError::invalid(ENTITY, &reason))?;

        // Never earlier than the row's own `updated_at`, for the reason `set_category` gives.
        let now = sql::to_stored_precision(ENTITY, self.now())?.max(row.sync.updated_at);
        let stamped = sql::millis_from_instant(ENTITY, now)?;
        connection
            .execute(
                "UPDATE transactions
                 SET direction = ?2, amount_minor = ?3, booked_at = ?4, category_id = ?5, label = ?6,
                     counterparty = ?7, note = ?8, status = ?9,
                     updated_at = max(updated_at + 1, ?10), device_id = ?11, dirty = 1
                 WHERE id = ?1 AND deleted_at IS NULL",
                rusqlite::params![
                    id.to_string(),
                    edited.direction.as_str(),
                    edited.amount.minor(),
                    sql::millis_from_instant(ENTITY, edited.booked_at)?,
                    edited.category_id.map(|category| category.to_string()),
                    edited.label,
                    edited.counterparty,
                    edited.note,
                    edited.status.as_str(),
                    stamped,
                    self.device_id().to_string()
                ],
            )
            .map_err(|error| StoreError::database("edit a transaction", &error))?;
        let written = one(&connection, id)?;
        drop(connection);
        self.published(&[Table::Transactions])?;
        Ok(written)
    }

    /// Files a row under a category, or under none, and returns the row as it now stands.
    ///
    /// A transfer leg is refused a category: a move between a person's own accounts is
    /// netted, not spent, and filing one leg would count it in the breakdown.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] if the row or the category does not exist,
    /// [`StoreError::Invalid`] for a transfer leg or a category of the other kind, or
    /// [`StoreError::Database`].
    pub fn set_category(
        &self,
        id: TxId,
        category: Option<CategoryId>,
    ) -> Result<Transaction, StoreError> {
        let connection = self.connection()?;
        let row = one(&connection, id)?;
        if let Some(category) = category {
            if row.transfer_id.is_some() {
                return Err(StoreError::Invalid {
                    entity: ENTITY,
                    reason: "a transfer between your own accounts is not filed under a category"
                        .to_owned(),
                });
            }
            categories::require(&connection, category, row.direction)?;
        }

        // Never earlier than the row's own `updated_at`: a clock stepped back on the handset
        // would otherwise write a row the schema refuses and the sync would misorder.
        let now = sql::to_stored_precision(ENTITY, self.now())?.max(row.sync.updated_at);
        let stamped = sql::millis_from_instant(ENTITY, now)?;
        connection
            .execute(
                // The device moves to this one: a later sync would settle two edits of one
                // row by when they were made and where, so the row must say it was here.
                "UPDATE transactions
                 SET category_id = ?2, updated_at = max(updated_at + 1, ?3), device_id = ?4, dirty = 1
                 WHERE id = ?1 AND deleted_at IS NULL",
                rusqlite::params![
                    id.to_string(),
                    category.map(|category| category.to_string()),
                    stamped,
                    self.device_id().to_string()
                ],
            )
            .map_err(|error| StoreError::database("file a transaction", &error))?;
        let filed = one(&connection, id)?;

        drop(connection);
        self.published(&[Table::Transactions])?;
        Ok(filed)
    }

    /// Marks a planned row as happened — paid, or received — and returns it as it stands.
    ///
    /// Only the status moves: the row keeps its date, amount, category and where it came
    /// from, so a payment from a series still says it was one. A row already settled is
    /// handed back as it is.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] if the row does not exist, or [`StoreError::Database`].
    pub fn mark_happened(&self, id: TxId) -> Result<Transaction, StoreError> {
        let connection = self.connection()?;
        let row = one(&connection, id)?;
        if row.status == TxStatus::Confirmed {
            return Ok(row);
        }
        // Settling one leg of a transfer would leave the pair half planned, half happened,
        // and the walk nets the two only as a pair.
        if row.transfer_id.is_some() {
            return Err(StoreError::Invalid {
                entity: ENTITY,
                reason: "a transfer between your own accounts is settled as a pair, not one side"
                    .to_owned(),
            });
        }
        // Never earlier than the row's own `updated_at`, for the reason `set_category` gives.
        let now = sql::to_stored_precision(ENTITY, self.now())?.max(row.sync.updated_at);
        let stamped = sql::millis_from_instant(ENTITY, now)?;
        connection
            .execute(
                "UPDATE transactions
                 SET status = 'confirmed', updated_at = max(updated_at + 1, ?2), device_id = ?3, dirty = 1
                 WHERE id = ?1 AND deleted_at IS NULL",
                rusqlite::params![id.to_string(), stamped, self.device_id().to_string()],
            )
            .map_err(|error| StoreError::database("mark a transaction as happened", &error))?;
        let settled = one(&connection, id)?;
        drop(connection);
        self.published(&[Table::Transactions])?;
        Ok(settled)
    }

    /// Moves money between two of a person's own accounts: two rows sharing one transfer
    /// id, out of one and into the other, written together or not at all.
    ///
    /// Both accounts are read and both rows written under one lock, so neither can be
    /// archived or deleted between the check and the insert.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] if either account does not exist, [`StoreError::Invalid`]
    /// for the same account twice, an amount of zero or less, an amount in another currency
    /// than either account's, or a pair the model refuses, or [`StoreError::Database`] if the inserts fail.
    pub fn record_transfer(&self, new: &NewTransfer) -> Result<[Transaction; 2], StoreError> {
        if new.from == new.to {
            return Err(StoreError::Invalid {
                entity: ENTITY,
                reason: "a move needs two different accounts".to_owned(),
            });
        }
        if new.amount.minor() <= 0 {
            return Err(StoreError::Invalid {
                entity: ENTITY,
                reason: "a move needs an amount above zero".to_owned(),
            });
        }
        let mut connection = self.connection()?;
        let transfer_id = TransferId::from(Uuid::now_v7());
        let leg = |account_id, direction| NewTransaction {
            account_id,
            direction,
            amount: new.amount,
            booked_at: new.booked_at,
            category_id: None,
            label: new.label.clone(),
            counterparty: None,
            note: new.note.clone(),
            status: new.status,
            source: TxSource::Manual,
        };
        let out = self.build_new(
            &connection,
            &leg(new.from, Direction::Out),
            None,
            Some(transfer_id),
        )?;
        let mut into = self.build_new(
            &connection,
            &leg(new.to, Direction::In),
            None,
            Some(transfer_id),
        )?;
        // One write, one moment: both sides carry the same stamp.
        into.sync = out.sync;
        validate_transfer_pair(&[out.clone(), into.clone()])
            .map_err(|reason| StoreError::invalid(ENTITY, &reason))?;

        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin a transfer", &error))?;
        insert(&transaction, &out)?;
        insert(&transaction, &into)?;
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit a transfer", &error))?;
        drop(connection);
        self.published(&[Table::Transactions])?;
        Ok([out, into])
    }

    /// Deletes both sides of a transfer, keeping tombstones as [`Store::delete_transaction`]
    /// does for one row.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] if no live row carries `transfer_id`, or
    /// [`StoreError::Database`].
    pub fn delete_transfer(&self, transfer_id: TransferId) -> Result<(), StoreError> {
        self.update_pair(
            transfer_id,
            "delete a transfer",
            "UPDATE transactions SET deleted_at = ?2, updated_at = max(updated_at + 1, ?2), device_id = ?3, dirty = 1
             WHERE transfer_id = ?1 AND deleted_at IS NULL",
        )
    }

    /// Marks both sides of a planned transfer as happened, together.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] if no live row carries `transfer_id`, or
    /// [`StoreError::Database`].
    pub fn settle_transfer(&self, transfer_id: TransferId) -> Result<(), StoreError> {
        self.update_pair(
            transfer_id,
            "settle a transfer",
            "UPDATE transactions SET status = 'confirmed', updated_at = max(updated_at + 1, ?2), device_id = ?3, dirty = 1
             WHERE transfer_id = ?1 AND deleted_at IS NULL AND status = 'pending'",
        )
    }

    /// Runs one update over both live legs of a transfer, in one statement, stamped now.
    ///
    /// `statement` takes the transfer id as `?1`, the stamp as `?2` and this device as `?3`.
    fn update_pair(
        &self,
        transfer_id: TransferId,
        operation: &'static str,
        statement: &str,
    ) -> Result<(), StoreError> {
        let connection = self.connection()?;
        let legs = query(
            &connection,
            "SELECT * FROM transactions WHERE transfer_id = ?1 AND deleted_at IS NULL",
            rusqlite::params![transfer_id.to_string()],
        )?;
        let Some(latest) = legs.iter().map(|leg| leg.sync.updated_at).max() else {
            return Err(StoreError::NotFound {
                entity: ENTITY,
                id: transfer_id.to_string(),
            });
        };
        // Never earlier than either leg's own `updated_at`, for the reason `set_category`
        // gives.
        let now = sql::to_stored_precision(ENTITY, self.now())?.max(latest);
        let stamped = sql::millis_from_instant(ENTITY, now)?;
        connection
            .execute(
                statement,
                rusqlite::params![
                    transfer_id.to_string(),
                    stamped,
                    self.device_id().to_string()
                ],
            )
            .map_err(|error| StoreError::database(operation, &error))?;
        drop(connection);
        self.published(&[Table::Transactions])
    }

    /// One live row by id.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] if no live row has the id, [`StoreError::Database`] if the
    /// query fails, or [`StoreError::UnreadableRow`] for a row that will not read back.
    pub fn transaction(&self, id: TxId) -> Result<Transaction, StoreError> {
        one(&*self.connection()?, id)
    }

    /// Every live row in one account, in the order the balance walk wants them.
    ///
    /// Pending rows included: the walk decides what a basis counts, and a query that
    /// dropped them here would make the outlook impossible to ask for.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the query fails, or [`StoreError::UnreadableRow`] for a
    /// row that will not read back.
    pub fn transactions_for_account(
        &self,
        account_id: AccountId,
    ) -> Result<Vec<Transaction>, StoreError> {
        for_account(&*self.connection()?, account_id)
    }

    /// Every live row, across every account.
    ///
    /// # Errors
    /// As [`Store::transactions_for_account`].
    pub fn transactions(&self) -> Result<Vec<Transaction>, StoreError> {
        all(&*self.connection()?)
    }
}

/// Inserts one built row, on a connection or transaction the caller already holds.
fn insert(connection: &rusqlite::Connection, transaction: &Transaction) -> Result<(), StoreError> {
    let now = transaction.sync.created_at;
    let booked_at = sql::millis_from_instant(ENTITY, transaction.booked_at)?;
    let stamped = sql::millis_from_instant(ENTITY, now)?;
    connection
        .execute(
            "INSERT INTO transactions (
                     id, account_id, direction, amount_minor, currency, booked_at,
                     category_id, label, counterparty, note, status, source,
                     source_ref, external_id, recurring_id, transfer_id,
                     created_at, updated_at, deleted_at, device_id, counted_minor
                 ) VALUES (
                     ?1, ?2, ?3, ?4, ?5, ?6,
                     ?7, ?8, ?9, ?10, ?11, ?12,
                     NULL, NULL, NULL, ?16,
                     ?13, ?13, NULL, ?14, ?15
                 )",
            rusqlite::params![
                transaction.id.to_string(),
                transaction.account_id.to_string(),
                transaction.direction.as_str(),
                transaction.amount.minor(),
                transaction.amount.currency().code(),
                booked_at,
                transaction.category_id.map(|id| id.to_string()),
                transaction.label,
                transaction.counterparty,
                transaction.note,
                transaction.status.as_str(),
                transaction.source.as_str(),
                stamped,
                transaction.sync.device_id.to_string(),
                transaction.counted.map(Money::minor),
                transaction.transfer_id.map(|id| id.to_string()),
            ],
        )
        .map_err(|error| StoreError::database("insert a transaction", &error))?;
    Ok(())
}

/// Every live row in one account, on a connection the caller already holds.
pub(crate) fn for_account(
    connection: &rusqlite::Connection,
    account_id: AccountId,
) -> Result<Vec<Transaction>, StoreError> {
    query(
        connection,
        "SELECT * FROM transactions
         WHERE account_id = ?1 AND deleted_at IS NULL
         ORDER BY booked_at, id",
        rusqlite::params![account_id.to_string()],
    )
}

/// One live row, on a connection the caller already holds.
pub(crate) fn one(connection: &rusqlite::Connection, id: TxId) -> Result<Transaction, StoreError> {
    query(
        connection,
        "SELECT * FROM transactions WHERE id = ?1 AND deleted_at IS NULL",
        rusqlite::params![id.to_string()],
    )?
    .pop()
    .ok_or_else(|| StoreError::NotFound {
        entity: ENTITY,
        id: id.to_string(),
    })
}

/// Every live row, on a connection the caller already holds.
pub(crate) fn all(connection: &rusqlite::Connection) -> Result<Vec<Transaction>, StoreError> {
    query(
        connection,
        "SELECT * FROM transactions
         WHERE deleted_at IS NULL
         ORDER BY booked_at, id",
        rusqlite::params![],
    )
}

/// Every live row booked from `from` to `through`, both included, planned rows too, on a
/// connection the caller already holds.
pub(crate) fn between(
    connection: &rusqlite::Connection,
    from: OffsetDateTime,
    through: OffsetDateTime,
) -> Result<Vec<Transaction>, StoreError> {
    query(
        connection,
        "SELECT * FROM transactions
         WHERE deleted_at IS NULL AND booked_at BETWEEN ?1 AND ?2
         ORDER BY booked_at, id",
        rusqlite::params![
            sql::millis_from_instant(ENTITY, from)?,
            sql::millis_from_instant(ENTITY, through)?
        ],
    )
}

/// Every live row filed under no category and not a transfer leg, oldest first, on a
/// connection the caller already holds. Filtered in SQL: it reruns on every write while
/// the sorting screen is open.
pub(crate) fn uncategorised(
    connection: &rusqlite::Connection,
) -> Result<Vec<Transaction>, StoreError> {
    query(
        connection,
        "SELECT * FROM transactions
         WHERE deleted_at IS NULL AND category_id IS NULL AND transfer_id IS NULL
         ORDER BY booked_at, id",
        rusqlite::params![],
    )
}

/// One query, so the row mapping and the error wording are written once.
fn query(
    connection: &rusqlite::Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<Vec<Transaction>, StoreError> {
    {
        let mut statement = connection
            .prepare(sql)
            .map_err(|error| StoreError::database("prepare a transaction query", &error))?;
        let rows = statement
            .query_map(params, |row| Ok(read(row)))
            .map_err(|error| StoreError::database("list transactions", &error))?;

        let mut transactions = Vec::new();
        for row in rows {
            transactions
                .push(row.map_err(|error| StoreError::database("read a transaction", &error))??);
        }
        Ok(transactions)
    }
}

/// Writes a row a series generated, on a connection the caller holds inside its own
/// transaction. A row the series already has on that date is skipped rather than refused:
/// the unique index on `(recurring_id, booked_at)` is the backstop that keeps a repeated
/// top-up from writing a payment twice. Returns whether the row was written.
pub(crate) fn insert_generated(
    connection: &rusqlite::Connection,
    row: &Transaction,
) -> Result<bool, StoreError> {
    row.validate()
        .map_err(|reason| StoreError::invalid(ENTITY, &reason))?;
    let written = connection
        .execute(
            "INSERT INTO transactions (
                 id, account_id, direction, amount_minor, currency, booked_at,
                 category_id, label, counterparty, note, status, source,
                 source_ref, external_id, recurring_id, transfer_id,
                 created_at, updated_at, deleted_at, device_id, dirty
             ) VALUES (
                 ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL, ?10, ?11,
                 NULL, NULL, ?12, NULL, ?13, ?13, NULL, ?14, 0
             )
             ON CONFLICT DO NOTHING",
            rusqlite::params![
                row.id.to_string(),
                row.account_id.to_string(),
                row.direction.as_str(),
                row.amount.minor(),
                row.amount.currency().code(),
                sql::millis_from_instant(ENTITY, row.booked_at)?,
                row.category_id.map(|id| id.to_string()),
                row.label,
                row.counterparty,
                row.status.as_str(),
                row.source.as_str(),
                row.recurring_id.map(|id| id.to_string()),
                sql::millis_from_instant(ENTITY, row.sync.created_at)?,
                row.sync.device_id.to_string(),
            ],
        )
        .map_err(|error| StoreError::database("insert a generated transaction", &error))?;
    Ok(written == 1)
}

/// Writes a row accepted from the inbox, with its bank reference and where it came from, on
/// a connection the caller holds inside its own transaction.
///
/// No `ON CONFLICT`: the caller has already decided which reference each row keeps, so a
/// clash with the unique reference index is a bug in that decision and fails loudly.
pub(crate) fn insert_accepted(
    connection: &rusqlite::Connection,
    row: &Transaction,
) -> Result<(), StoreError> {
    row.validate()
        .map_err(|reason| StoreError::invalid(ENTITY, &reason))?;
    let stamped = sql::millis_from_instant(ENTITY, row.sync.created_at)?;
    connection
        .execute(
            "INSERT INTO transactions (
                 id, account_id, direction, amount_minor, currency, booked_at,
                 category_id, label, counterparty, note, status, source,
                 source_ref, external_id, recurring_id, transfer_id,
                 created_at, updated_at, deleted_at, device_id
             ) VALUES (
                 ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL, ?10, ?11,
                 ?12, ?13, NULL, NULL, ?14, ?14, NULL, ?15
             )",
            rusqlite::params![
                row.id.to_string(),
                row.account_id.to_string(),
                row.direction.as_str(),
                row.amount.minor(),
                row.amount.currency().code(),
                sql::millis_from_instant(ENTITY, row.booked_at)?,
                row.category_id.map(|id| id.to_string()),
                row.label,
                row.counterparty,
                row.status.as_str(),
                row.source.as_str(),
                row.source_ref,
                row.external_id,
                stamped,
                row.sync.device_id.to_string(),
            ],
        )
        .map_err(|error| StoreError::database("insert an accepted transaction", &error))?;
    Ok(())
}

/// Reads one row.
pub(crate) fn read(row: &rusqlite::Row<'_>) -> Result<Transaction, StoreError> {
    let reader = Reader::new(ENTITY, row)?;
    let currency = reader.currency("currency")?;
    Ok(Transaction {
        id: reader.id("id")?,
        account_id: reader.id("account_id")?,
        direction: reader.variant("direction")?,
        amount: reader.money("amount_minor", currency)?,
        booked_at: reader.instant("booked_at")?,
        category_id: reader.optional_id("category_id")?,
        label: reader.text("label")?,
        counterparty: reader.optional_text("counterparty")?,
        note: reader.optional_text("note")?,
        status: reader.variant("status")?,
        source: reader.variant("source")?,
        source_ref: reader.optional_text("source_ref")?,
        external_id: reader.optional_text("external_id")?,
        recurring_id: reader.optional_id("recurring_id")?,
        transfer_id: reader.optional_id("transfer_id")?,
        counted: reader.optional_money("counted_minor", currency)?,
        sync: SyncMeta {
            created_at: reader.instant("created_at")?,
            updated_at: reader.instant("updated_at")?,
            deleted_at: reader.optional_instant("deleted_at")?,
            device_id: reader.id("device_id")?,
        },
    })
}
