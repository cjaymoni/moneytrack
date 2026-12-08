//! Backing the ledger up to a passphrase-encrypted file, and restoring from one.
//!
//! The app owns the files: it writes to a temporary path and hands the bytes to the system
//! save dialog, and on the way back copies what the person picked to a temporary path
//! first. A restore brings the copy it is given up to date in place, so it must never be
//! handed the person's own file.

use std::path::Path;

use mt_store::{BackupSummary, MIN_PASSPHRASE_CHARS};

use crate::scalar;
use crate::store::{Store, StoreError, blocking, hold};

/// What a backup holds, read without restoring it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BackupSummaryDto {
    /// When it was written, as RFC 3339 in UTC.
    pub written_at: String,
    /// The schema revision it was written at.
    pub schema_version: i64,
    /// Accounts in it.
    pub accounts: u32,
    /// Transactions in it.
    pub transactions: u32,
}

/// The fewest characters a backup passphrase may have, for the form to check as it is typed.
#[uniffi::export]
#[must_use]
pub fn min_passphrase_chars() -> u32 {
    u32::try_from(MIN_PASSPHRASE_CHARS).unwrap_or(u32::MAX)
}

/// Reads what a backup holds without restoring it, so the app can show it before asking
/// whether to replace everything.
///
/// # Errors
/// [`StoreError::Unreadable`] for the wrong passphrase or a file that is not a database,
/// [`StoreError::Invalid`] for a file that is missing or not a Moneytrack backup,
/// [`StoreError::SchemaTooNew`] for one from a later build, or a database error.
#[uniffi::export(async_runtime = "tokio")]
pub async fn inspect_backup(
    path: String,
    passphrase: String,
) -> Result<BackupSummaryDto, StoreError> {
    let summary = blocking("read a backup", move || {
        mt_store::inspect_backup(Path::new(&path), &passphrase)
    })
    .await?;
    summary_out(&summary)
}

#[uniffi::export(async_runtime = "tokio")]
impl Store {
    /// Writes the whole ledger to a new file at `path`, encrypted under `passphrase`.
    ///
    /// # Errors
    /// [`StoreError::Invalid`] for a passphrase shorter than [`min_passphrase_chars`] or a
    /// file already at `path`, or a database error. Nothing is left at `path` on failure.
    pub async fn back_up(
        &self,
        path: String,
        passphrase: String,
    ) -> Result<BackupSummaryDto, StoreError> {
        let store = self.device();
        let summary = blocking("write a backup", move || {
            store.back_up(Path::new(&path), &passphrase)
        })
        .await?;
        summary_out(&summary)
    }

    /// Replaces everything in the ledger with what the backup at `path` holds. The device
    /// keeps its own id. All or nothing: on any failure the ledger is as it was.
    ///
    /// `path` must be a copy the app can spare, since it is brought up to date in place.
    ///
    /// On a device in a shared ledger, a backup is not restored when it would send the
    /// ledger's members rows they may never have had: rows another device had not sent, or,
    /// from a backup taken outside this ledger, every row this device wrote.
    ///
    /// # Errors
    /// As [`inspect_backup`]; [`StoreError::WouldShare`] as above, to ask the person and
    /// then call [`Store::restore_sharing_unsent`]; or a database error from a backup whose
    /// rows do not hold together.
    pub async fn restore(
        &self,
        path: String,
        passphrase: String,
    ) -> Result<BackupSummaryDto, StoreError> {
        let store = self.device();
        let lock = self.sharing_lock();
        let summary = blocking("restore a backup", move || {
            // A sync running meanwhile would save positions the restore just emptied.
            let _held = hold(&lock);
            store.restore(Path::new(&path), &passphrase)
        })
        .await?;
        summary_out(&summary)
    }

    /// [`Store::restore`], once the person has agreed that rows another device had not sent
    /// go to the members of the shared ledger this device is in.
    ///
    /// # Errors
    /// As [`Store::restore`], never [`StoreError::WouldShare`].
    pub async fn restore_sharing_unsent(
        &self,
        path: String,
        passphrase: String,
    ) -> Result<BackupSummaryDto, StoreError> {
        let store = self.device();
        let lock = self.sharing_lock();
        let summary = blocking("restore a backup", move || {
            // A sync running meanwhile would save positions the restore just emptied.
            let _held = hold(&lock);
            store.restore_sharing_unsent(Path::new(&path), &passphrase)
        })
        .await?;
        summary_out(&summary)
    }
}

/// Widened to u32 at the boundary, as every count is.
fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn summary_out(summary: &BackupSummary) -> Result<BackupSummaryDto, StoreError> {
    Ok(BackupSummaryDto {
        written_at: scalar::format_instant("written_at", summary.written_at)?,
        schema_version: summary.schema_version,
        accounts: count(summary.accounts),
        transactions: count(summary.transactions),
    })
}
