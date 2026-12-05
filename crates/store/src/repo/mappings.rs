//! Import mappings: which column of an account's CSV statements holds what, kept so the
//! person says it once per account.
//!
//! The shape is `mt-core`'s [`Mapping`], stored as its JSON. It is validated by the core on
//! the way in and again on the way out, so a mapping this build cannot use is refused rather
//! than half-applied to someone's statement.

use mt_core::ids::AccountId;
use mt_core::ingest::csv::Mapping;
use time::OffsetDateTime;

use crate::error::StoreError;
use crate::open::Store;
use crate::sql;

/// The table, for error messages.
const ENTITY: &str = "import mapping";

impl Store {
    /// The column mapping last used to import a CSV statement into this account, if any.
    ///
    /// # Errors
    /// [`StoreError::UnreadableRow`] for a stored mapping this build cannot read or use, or
    /// [`StoreError::Database`] if the query fails.
    pub fn import_mapping(&self, account_id: AccountId) -> Result<Option<Mapping>, StoreError> {
        let connection = self.connection()?;
        let stored = connection.query_row(
            "SELECT mapping FROM import_mappings WHERE account_id = ?1",
            [account_id.to_string()],
            |row| row.get::<_, String>(0),
        );
        let json = match stored {
            Ok(json) => json,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(error) => return Err(StoreError::database("read an import mapping", &error)),
        };
        let mapping: Mapping = serde_json::from_str(&json)
            .map_err(|error| StoreError::column(ENTITY, account_id, "mapping", error))?;
        mapping
            .validate()
            .map_err(|error| StoreError::column(ENTITY, account_id, "mapping", error))?;
        Ok(Some(mapping))
    }
}

/// Keeps `mapping` as the account's, replacing any before it, on a connection the caller
/// holds inside its own transaction.
///
/// # Errors
/// [`StoreError::Invalid`] for a mapping the core refuses, or [`StoreError::Database`].
pub(crate) fn save(
    connection: &rusqlite::Connection,
    account_id: AccountId,
    mapping: &Mapping,
    now: OffsetDateTime,
) -> Result<(), StoreError> {
    mapping.validate().map_err(|error| StoreError::Invalid {
        entity: ENTITY,
        reason: error.to_string(),
    })?;
    let json = serde_json::to_string(mapping).map_err(|error| StoreError::Invalid {
        entity: ENTITY,
        reason: error.to_string(),
    })?;
    connection
        .execute(
            "INSERT INTO import_mappings (account_id, mapping, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (account_id) DO UPDATE SET mapping = excluded.mapping,
                 updated_at = excluded.updated_at",
            rusqlite::params![
                account_id.to_string(),
                json,
                sql::millis_from_instant(ENTITY, now)?
            ],
        )
        .map_err(|error| StoreError::database("save an import mapping", &error))?;
    Ok(())
}
