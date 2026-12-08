//! Running the schema, and refusing a file this build does not understand.
//!
//! The scripts in `db/sqlite/` are not a description of the device database any more. They
//! are the device database: compiled into this crate and executed, in order, on open. Under
//! Flutter it was a statement of intent that a drift schema mirrored, and keeping the two
//! in agreement was a job for a test. There is nothing to mirror now.

use rusqlite::Connection;

use crate::counts;
use crate::error::StoreError;
use crate::rekey;

/// The schema this build runs.
pub const SCHEMA_VERSION: i64 = 6;

/// The revision that renames planned rows and starters to the ids every device gives them,
/// in Rust after its script (`crate::rekey`).
const SHARED_IDS_REVISION: i64 = 3;

/// The revision that gives the adjustments already written the counts they settle, in Rust
/// after its script (`crate::counts`).
const COUNTS_REVISION: i64 = 4;

/// Every revision, in order: the script that takes a file from the previous version to this
/// one. `include_str!` rather than copies, so each revision is one file. A revision is never
/// edited once a build has shipped it; a change is a new revision.
const REVISIONS: &[(i64, &str)] = &[
    (1, include_str!("../../../db/sqlite/0001_init.sql")),
    (2, include_str!("../../../db/sqlite/0002_import.sql")),
    (3, include_str!("../../../db/sqlite/0003_shared_ids.sql")),
    (4, include_str!("../../../db/sqlite/0004_counts.sql")),
    (
        5,
        include_str!("../../../db/sqlite/0005_sync_positions.sql"),
    ),
    (6, include_str!("../../../db/sqlite/0006_shared_ledger.sql")),
];

/// Brings an open connection up to [`SCHEMA_VERSION`].
///
/// An empty file gets every revision. A file at an earlier version gets the revisions after
/// it, so a phone that already holds a ledger keeps its rows. A file already at this version
/// is left alone. A file from a newer build is refused rather than opened: this build would
/// not see the columns it does not know about, and would then write rows that silently
/// dropped them.
///
/// # Errors
/// [`StoreError::SchemaTooNew`] for a file from a later build, or
/// [`StoreError::Database`] if a revision will not run.
pub(crate) fn migrate(connection: &mut Connection) -> Result<(), StoreError> {
    let version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|error| StoreError::database("read the schema version", &error))?;

    if version == SCHEMA_VERSION {
        return Ok(());
    }
    if version > SCHEMA_VERSION {
        return Err(StoreError::SchemaTooNew {
            found: version,
            known: SCHEMA_VERSION,
        });
    }

    // One transaction for every revision still to run: a half-upgraded file is worse than
    // one left where it was, and SQLite is happy to run DDL transactionally. Each script
    // ends by setting `user_version` itself, inside the transaction, so a failure part way
    // leaves the version where the file's tables still are. The `PRAGMA foreign_keys` line in
    // revision 1 is a no-op in here, which is why the connection sets it on the way in.
    let transaction = connection
        .transaction()
        .map_err(|error| StoreError::database("begin the migration", &error))?;
    for (revision, script) in REVISIONS.iter().filter(|(revision, _)| *revision > version) {
        transaction.execute_batch(script).map_err(|error| {
            StoreError::database(format!("apply schema revision {revision}"), &error)
        })?;
        // The revisions with a step SQL cannot do: one needs a hash, one a balance walk.
        if *revision == SHARED_IDS_REVISION {
            rekey::rekey_shared_rows(&transaction)?;
        }
        if *revision == COUNTS_REVISION {
            counts::fill_in_counts(&transaction)?;
        }
    }
    transaction
        .commit()
        .map_err(|error| StoreError::database("commit the migration", &error))
}

#[cfg(test)]
mod tests {
    use super::{REVISIONS, SCHEMA_VERSION};

    #[test]
    fn the_revisions_count_up_from_one_to_the_schema_version() {
        let numbers: Vec<i64> = REVISIONS.iter().map(|(revision, _)| *revision).collect();
        let expected: Vec<i64> = (1..=SCHEMA_VERSION).collect();
        assert_eq!(numbers, expected);
    }

    #[test]
    fn every_revision_sets_the_version_it_brings_the_file_to() {
        for (revision, script) in REVISIONS {
            assert!(
                script.contains(&format!("PRAGMA user_version = {revision};")),
                "revision {revision} does not set user_version to {revision}"
            );
        }
    }
}
