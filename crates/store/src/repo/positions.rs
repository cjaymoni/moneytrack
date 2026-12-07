//! How far this device has applied each slot of a shared ledger, its own included.
//!
//! The sync's `Syncer` keeps these while it runs (`mt_sync::transport`); the store keeps
//! them between launches, so a sync starts after the last entry it applied rather than from
//! the top of every log, and notices a slot rolled back to an older copy. A restore empties
//! them (`crate::backup`), and the next sync reads every slot from the top.

use std::collections::BTreeMap;

use mt_sync::log::Epoch;
use mt_sync::transport::{Position, SlotId};

use crate::error::StoreError;
use crate::open::Store;

/// For error messages.
const ENTITY: &str = "sync position";

/// The longest slot name kept, as the schema allows.
const MAX_SLOT_LEN: usize = 256;

impl Store {
    /// How far each slot was applied, as [`Store::save_sync_positions`] left them; empty
    /// before the first sync and after a restore.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the read fails, or [`StoreError::UnreadableRow`] for an
    /// epoch that is not one or a position that does not fit the count it stands for.
    pub fn sync_positions(&self) -> Result<BTreeMap<SlotId, Position>, StoreError> {
        let connection = self.connection()?;
        let mut statement = connection
            .prepare("SELECT slot, epoch, applied_through FROM sync_positions")
            .map_err(|error| StoreError::database("read sync positions", &error))?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|error| StoreError::database("read sync positions", &error))?;
        let mut positions = BTreeMap::new();
        for row in rows {
            let (slot, epoch, applied_through) =
                row.map_err(|error| StoreError::database("read a sync position", &error))?;
            let epoch = Epoch::parse(&epoch)
                .map_err(|error| StoreError::column(ENTITY, &slot, "epoch", error))?;
            let through = u64::try_from(applied_through)
                .map_err(|error| StoreError::column(ENTITY, &slot, "applied_through", error))?;
            positions.insert(SlotId::new(slot), Position { epoch, through });
        }
        Ok(positions)
    }

    /// Replaces every kept position with `positions`, all or none.
    ///
    /// # Errors
    /// Nothing is written on any of these: [`StoreError::Invalid`] for a slot name that is
    /// empty or longer than 256 bytes, or a position past what SQLite counts to;
    /// [`StoreError::Database`] if the write fails.
    pub fn save_sync_positions(
        &self,
        positions: &BTreeMap<SlotId, Position>,
    ) -> Result<(), StoreError> {
        let mut checked = Vec::with_capacity(positions.len());
        for (slot, position) in positions {
            checked.push((
                checked_slot(slot)?,
                position.epoch.to_string(),
                checked_position(slot, position.through)?,
            ));
        }
        let mut connection = self.connection()?;
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin saving sync positions", &error))?;
        transaction
            .execute("DELETE FROM sync_positions", [])
            .map_err(|error| StoreError::database("clear sync positions", &error))?;
        for (slot, epoch, applied_through) in checked {
            transaction
                .execute(
                    "INSERT INTO sync_positions (slot, epoch, applied_through)
                     VALUES (?1, ?2, ?3)",
                    rusqlite::params![slot, epoch, applied_through],
                )
                .map_err(|error| StoreError::database("save a sync position", &error))?;
        }
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit sync positions", &error))
    }
}

fn checked_slot(slot: &SlotId) -> Result<&str, StoreError> {
    let name = slot.as_str();
    if name.is_empty() || name.len() > MAX_SLOT_LEN {
        return Err(StoreError::Invalid {
            entity: ENTITY,
            reason: format!(
                "a slot name is 1 to {MAX_SLOT_LEN} bytes, not {}",
                name.len()
            ),
        });
    }
    Ok(name)
}

fn checked_position(slot: &SlotId, applied_through: u64) -> Result<i64, StoreError> {
    i64::try_from(applied_through).map_err(|_| StoreError::Invalid {
        entity: ENTITY,
        reason: format!("position {applied_through} in slot {slot} is past what can be kept"),
    })
}
