//! The shared ledger this device belongs to: its folder, its slots, the key they are sealed
//! under, and the slot this device writes.
//!
//! Kept so a sync after a relaunch knows where to read and write without the person being
//! invited again (`docs/PLAN.md`, "Sync"). One shared ledger at a time. The key stays in the
//! encrypted ledger file and never leaves it in a backup (`crate::backup`).

use mt_sync::invite::{FolderId, Invitation};
use mt_sync::seal::LedgerKey;
use mt_sync::transport::SlotId;
use rusqlite::OptionalExtension;

use crate::change::Table;
use crate::error::StoreError;
use crate::open::Store;
use crate::repo::syncing;
use crate::sql;

/// For error messages.
const ENTITY: &str = "shared ledger";

/// The shared ledger this device belongs to, as it keeps it.
#[derive(Debug)]
pub struct SharedLedger {
    /// The folder, its slots and the key: enough to invite another device.
    pub invitation: Invitation,
    /// The slot this device writes, once it has claimed one.
    pub own_slot: Option<SlotId>,
}

impl Store {
    /// Joins the shared ledger `invitation` describes: keeps its folder, slots and key.
    /// The device claims a slot afterwards and records it with [`Store::set_own_slot`].
    ///
    /// Everything this ledger holds goes to the shared one: rows another device wrote —
    /// kept from a ledger it left, or from a backup — become this device's writes, stamped a
    /// millisecond after their own, so this device sends them along with its own. The first
    /// push therefore carries the whole ledger, and a ledger too large for one slot
    /// (`mt_sync::transport::MAX_SLOT_BYTES`) cannot push at all until logs can be trimmed.
    ///
    /// # Errors
    /// [`StoreError::Invalid`] if this device is already in a shared ledger (leave it first
    /// with [`Store::leave_shared_ledger`]); [`StoreError::Database`] if the write fails.
    /// An error from telling the screens afterwards comes back too, though the device has
    /// joined by then: [`Store::shared_ledger`] says so.
    pub fn join_shared_ledger(&self, invitation: &Invitation) -> Result<(), StoreError> {
        let slots = serde_json::to_string(invitation.slots())
            .map_err(|error| invalid(format!("its slots cannot be kept: {error}")))?;
        let joined_at = sql::millis_from_instant(ENTITY, self.now())?;
        let mut connection = self.connection()?;
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin joining a shared ledger", &error))?;
        // The single row's key makes a second join fail in SQLite itself, so two joins at
        // once cannot both land.
        transaction
            .execute(
                "INSERT INTO shared_ledger (id, folder, slots, own_slot, ledger_key, joined_at)
                 VALUES (1, ?1, ?2, NULL, ?3, ?4)",
                rusqlite::params![
                    invitation.folder().as_str(),
                    slots,
                    invitation.key().as_bytes().as_slice(),
                    joined_at
                ],
            )
            .map_err(|error| {
                if is_already_joined(&error) {
                    invalid("this device is already in a shared ledger; leave it first")
                } else {
                    StoreError::database("join a shared ledger", &error)
                }
            })?;
        syncing::adopt_all(&transaction, self.device_id())?;
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit joining a shared ledger", &error))?;
        drop(connection);
        // Adopted rows are written again; screens holding them read them afresh.
        self.published(&Table::ALL)
    }

    /// The shared ledger this device belongs to, or `None`.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the read fails; [`StoreError::UnreadableRow`] if what is
    /// kept is not an invitation this build accepts — one a later build's tighter rules for
    /// ids or code length refuse, say. The way on is to leave and be invited again.
    pub fn shared_ledger(&self) -> Result<Option<SharedLedger>, StoreError> {
        let connection = self.connection()?;
        let kept = connection
            .query_row(
                "SELECT folder, slots, own_slot, ledger_key FROM shared_ledger WHERE id = 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        zeroize::Zeroizing::new(row.get::<_, Vec<u8>>(3)?),
                    ))
                },
            )
            .optional()
            .map_err(|error| StoreError::database("read the shared ledger", &error))?;
        let Some((folder, slots, own_slot, key)) = kept else {
            return Ok(None);
        };
        let slots: Vec<SlotId> = serde_json::from_str(&slots)
            .map_err(|error| StoreError::column(ENTITY, &folder, "slots", error))?;
        let key = LedgerKey::from_bytes(&key)
            .map_err(|error| StoreError::column(ENTITY, &folder, "ledger_key", error))?;
        let invitation = Invitation::new(FolderId::new(folder.clone()), slots, key)
            .map_err(|error| StoreError::column(ENTITY, &folder, "slots", error))?;
        Ok(Some(SharedLedger {
            invitation,
            own_slot: own_slot.map(SlotId::new),
        }))
    }

    /// Records `slot` as the one this device writes, after claiming it
    /// (`mt_sync::claim::claim_slot`), or after claiming another when its slot was taken.
    ///
    /// # Errors
    /// [`StoreError::Invalid`] if this device is in no shared ledger, or `slot` is not one of
    /// its slots; [`StoreError::Database`] if the write fails.
    pub fn set_own_slot(&self, slot: &SlotId) -> Result<(), StoreError> {
        let Some(shared) = self.shared_ledger()? else {
            return Err(invalid("this device is in no shared ledger"));
        };
        if !shared.invitation.slots().contains(slot) {
            return Err(invalid(format!(
                "slot {slot} is not one of the shared ledger's"
            )));
        }
        let connection = self.connection()?;
        // The folder is matched too: a leave and a join between the read above and this
        // write would otherwise record a slot of the old folder in the new one.
        let changed = connection
            .execute(
                "UPDATE shared_ledger SET own_slot = ?1 WHERE id = 1 AND folder = ?2",
                rusqlite::params![slot.as_str(), shared.invitation.folder().as_str()],
            )
            .map_err(|error| StoreError::database("record this device's slot", &error))?;
        if changed == 0 {
            return Err(invalid(
                "the shared ledger changed while its slot was recorded",
            ));
        }
        Ok(())
    }

    /// Leaves the shared ledger: forgets its folder, slots, key and how far each slot was
    /// read. The rows it brought stay in this ledger. Leaving when in none does nothing.
    ///
    /// The app drops its `mt_sync::transport::Syncer` first: one still running would push
    /// to the old folder, and saving its positions would put back what this forgot.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the write fails, in which case nothing is forgotten; or,
    /// after the leave has happened, if the log cannot be checkpointed or the wiping setting
    /// put back. The device has left either way: [`Store::shared_ledger`] says so, and
    /// leaving again is harmless.
    pub fn leave_shared_ledger(&self) -> Result<(), StoreError> {
        let mut connection = self.connection()?;
        // The key is overwritten, not only unlinked, so no free page of the file keeps it.
        // SQLCipher already wipes by default; this makes sure, and puts back what was there.
        let was_wiping: i64 = connection
            .query_row("PRAGMA secure_delete", [], |row| row.get(0))
            .map_err(|error| StoreError::database("read how deletes are wiped", &error))?;
        connection
            .execute_batch("PRAGMA secure_delete = ON;")
            .map_err(|error| StoreError::database("prepare to forget the key", &error))?;
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin leaving the shared ledger", &error))?;
        transaction
            .execute("DELETE FROM shared_ledger", [])
            .map_err(|error| StoreError::database("forget the shared ledger", &error))?;
        transaction
            .execute("DELETE FROM sync_positions", [])
            .map_err(|error| StoreError::database("forget the sync positions", &error))?;
        let left = transaction
            .commit()
            .map_err(|error| StoreError::database("commit leaving the shared ledger", &error));
        // The write-ahead log still holds the page as it was before the delete until a
        // checkpoint copies the wiped page back and empties it. Inside SQLCipher either way;
        // this is so the key is not left about at all.
        // A checkpoint held back by a reader reports that in its row rather than failing, and
        // leaves the log for the next one: the key is still inside SQLCipher meanwhile.
        let checkpointed = left.and_then(|()| {
            connection
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
                .map_err(|error| {
                    StoreError::database("clear the forgotten key from the log", &error)
                })
        });
        let restored = connection
            .execute_batch(&format!("PRAGMA secure_delete = {was_wiping};"))
            .map_err(|error| StoreError::database("put back how deletes are wiped", &error));
        checkpointed.and(restored)
    }
}

fn is_already_joined(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _)
            if failure.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
    )
}

fn invalid(reason: impl Into<String>) -> StoreError {
    StoreError::Invalid {
        entity: ENTITY,
        reason: reason.into(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn store_in(directory: &tempfile::TempDir) -> Store {
        Store::open_with(
            &directory.path().join("ledger.db"),
            &[7_u8; crate::open::KEY_LEN],
            std::sync::Arc::new(crate::clock::SystemClock),
        )
        .unwrap()
    }

    fn wiping(store: &Store) -> i64 {
        store
            .connection()
            .unwrap()
            .query_row("PRAGMA secure_delete", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn leaving_puts_back_how_deletes_were_wiped() {
        let directory = tempfile::TempDir::new().unwrap();
        let store = store_in(&directory);
        for before in [0, 1, 2] {
            store
                .connection()
                .unwrap()
                .execute_batch(&format!("PRAGMA secure_delete = {before};"))
                .unwrap();
            // What this build keeps, read back: FAST is kept only where SQLite was built for it.
            let kept = wiping(&store);
            store.leave_shared_ledger().unwrap();
            assert_eq!(wiping(&store), kept);
        }
    }
}
