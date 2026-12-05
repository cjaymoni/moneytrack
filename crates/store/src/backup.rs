//! Backups: the ledger written out as one file encrypted under a passphrase the person
//! chooses, and read back onto any device.
//!
//! The ledger file itself cannot be a backup: its key never leaves the device that made it.
//! A backup is a second SQLCipher database holding the same tables, keyed by the passphrase
//! through SQLCipher's own key derivation (PBKDF2-HMAC-SHA512, salted per file), with every
//! page authenticated. Written and read here, so every app makes the same file and any app
//! restores another's.
//!
//! Restoring replaces every table but one: `sync_state`, which holds this installation's
//! device id. A restored phone stays itself, so a sync between it and the phone the backup
//! came from cannot mistake one for the other.

use std::path::Path;

use rusqlite::{Connection, OpenFlags};
use time::OffsetDateTime;
use unicode_normalization::UnicodeNormalization;

use crate::change::Table;
use crate::error::StoreError;
use crate::migrate::{self, SCHEMA_VERSION};
use crate::open::Store;
use crate::sql;

/// The shortest passphrase a backup is made under.
///
/// A backup file may sit in someone's Drive for years, open to anyone who gets the file to
/// guess at offline. Ten characters is the floor that keeps a guessing attack on the slow key
/// derivation out of reach for anything but a passphrase from a word list.
pub const MIN_PASSPHRASE_CHARS: usize = 10;

/// The longest passphrase accepted: far beyond anything typed, short of anything abusive.
const MAX_PASSPHRASE_CHARS: usize = 1_024;

/// Marks a file as a Moneytrack backup, in SQLite's header: "MTLB".
const APPLICATION_ID: i32 = 0x4D54_4C42;

/// The name a backup is attached under while it is written or read.
const ATTACHED: &str = "backup";

/// Tables a restore leaves as they are: this installation's own identity.
const KEPT_ON_RESTORE: &[&str] = &["sync_state"];

/// Tables in a backup that are not ledger tables: its own description.
const BACKUP_ONLY: &[&str] = &["backup_info"];

/// For error messages.
const ENTITY: &str = "backup";

/// What a backup holds, as shown before it is restored and after it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupSummary {
    /// When it was written, by the clock of the device that wrote it.
    pub written_at: OffsetDateTime,
    /// The schema revision it was written at.
    pub schema_version: i64,
    /// Accounts in it, deleted ones left out.
    pub accounts: usize,
    /// Rows in it, deleted ones left out.
    pub transactions: usize,
}

impl Store {
    /// Writes the whole ledger to a new file at `to`, encrypted under `passphrase`.
    ///
    /// The file must not exist yet: a backup never overwrites anything. If writing fails
    /// part way, the partial file is removed.
    ///
    /// # Errors
    /// [`StoreError::Invalid`] for a passphrase shorter than [`MIN_PASSPHRASE_CHARS`] or
    /// absurdly long, a path that is not text, or a file already at `to`;
    /// [`StoreError::Database`] if the export fails.
    pub fn back_up(&self, to: &Path, passphrase: &str) -> Result<BackupSummary, StoreError> {
        let passphrase = checked_passphrase(passphrase)?;
        let path = path_text(to)?;
        if to.exists() {
            return Err(invalid(
                "a file is already there; a backup never overwrites one",
            ));
        }
        let written_at = sql::to_stored_precision(ENTITY, self.now())?;
        let connection = self.connection()?;
        // SQLite may have made the file before refusing it; nothing was there before.
        attach(&connection, path, &passphrase).map_err(|error| remove_partial(to, error))?;
        let written = export(&connection, written_at, self.device_id().to_string());
        let detached = detach(&connection);
        drop(connection);
        match (written, detached) {
            (Ok(summary), Ok(())) => Ok(summary),
            (Err(error), _) | (Ok(_), Err(error)) => Err(remove_partial(to, error)),
        }
    }

    /// Replaces the ledger with the backup at `from`, all at once or not at all.
    ///
    /// Every table but `sync_state` is emptied and refilled from the backup in one
    /// transaction. A backup from an older build is brought up to this one first, in the file
    /// itself, so `from` must be a copy the app made, never the person's own file.
    ///
    /// # Errors
    /// As [`inspect_backup`], or [`StoreError::Database`] if the copy fails, in which case the
    /// ledger is as it was. Once the copy has committed this returns `Ok`.
    pub fn restore(&self, from: &Path, passphrase: &str) -> Result<BackupSummary, StoreError> {
        let passphrase = normalised(passphrase);
        let path = path_text(from)?;
        let summary = {
            let mut backup = open_backup(from, &passphrase, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
            let summary = summarise(&backup)?;
            migrate::migrate(&mut backup)?;
            summary
        };

        let mut connection = self.connection()?;
        attach(&connection, path, &passphrase)?;
        let copied = replace_tables(&mut connection);
        // A detach that fails leaves the scratch copy attached, which the next attach clears.
        // It is not the restore's failure: once the copy has committed, the ledger is the
        // backup's, and saying otherwise would leave the screens showing the old one.
        let _still_attached = detach(&connection);
        drop(connection);
        copied?;
        self.published(&Table::ALL)?;
        Ok(summary)
    }
}

/// Reads what a backup holds without changing it or the ledger.
///
/// # Errors
/// [`StoreError::Unreadable`] if the passphrase does not open the file or it is not a
/// database at all — the two cannot be told apart; [`StoreError::Invalid`] for a database
/// that is not a Moneytrack backup or a path that is not text; [`StoreError::SchemaTooNew`]
/// for a backup from a later build; [`StoreError::Database`] if it will not read.
pub fn inspect_backup(from: &Path, passphrase: &str) -> Result<BackupSummary, StoreError> {
    path_text(from)?;
    let backup = open_backup(
        from,
        &normalised(passphrase),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    summarise(&backup)
}

/// The passphrase as the key derivation sees it: NFC, so "é" typed as one character on one
/// keyboard and as a letter and an accent on another is the same passphrase.
fn normalised(passphrase: &str) -> String {
    passphrase.nfc().collect()
}

/// A passphrase long enough to write a backup under, normalised.
fn checked_passphrase(passphrase: &str) -> Result<String, StoreError> {
    let passphrase = normalised(passphrase);
    let length = passphrase.chars().count();
    if length < MIN_PASSPHRASE_CHARS {
        return Err(StoreError::Invalid {
            entity: "passphrase",
            reason: format!("use at least {MIN_PASSPHRASE_CHARS} characters"),
        });
    }
    if length > MAX_PASSPHRASE_CHARS {
        return Err(StoreError::Invalid {
            entity: "passphrase",
            reason: format!("use at most {MAX_PASSPHRASE_CHARS} characters"),
        });
    }
    Ok(passphrase)
}

fn path_text(path: &Path) -> Result<&str, StoreError> {
    path.to_str()
        .ok_or_else(|| invalid("the file's path is not text"))
}

fn invalid(reason: &str) -> StoreError {
    StoreError::Invalid {
        entity: ENTITY,
        reason: reason.to_owned(),
    }
}

/// Attaches the file at `path` as [`ATTACHED`], keyed by the passphrase, first letting go of
/// one an earlier call could not detach, so a failed detach never blocks the next backup or
/// restore. The passphrase is bound, not spliced: it is anything the person typed. Bound as
/// text, SQLCipher runs it through its key derivation; a blob would be taken as a raw key.
fn attach(connection: &Connection, path: &str, passphrase: &str) -> Result<(), StoreError> {
    let is_left_attached = connection
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_database_list WHERE name = ?1)",
            [ATTACHED],
            |row| row.get::<_, bool>(0),
        )
        .map_err(|error| StoreError::database("look for a backup left attached", &error))?;
    if is_left_attached {
        detach(connection)?;
    }
    connection
        .execute(
            &format!("ATTACH DATABASE ?1 AS {ATTACHED} KEY ?2"),
            rusqlite::params![path, passphrase],
        )
        .map(|_| ())
        .map_err(|error| StoreError::database("attach a backup", &error))
}

fn detach(connection: &Connection) -> Result<(), StoreError> {
    connection
        .execute_batch(&format!("DETACH DATABASE {ATTACHED};"))
        .map_err(|error| StoreError::database("detach a backup", &error))
}

/// Copies the ledger into the attached file and describes it there.
fn export(
    connection: &Connection,
    written_at: OffsetDateTime,
    device_id: String,
) -> Result<BackupSummary, StoreError> {
    connection
        .query_row(
            &format!("SELECT sqlcipher_export('{ATTACHED}')"),
            [],
            |_| Ok(()),
        )
        .map_err(|error| StoreError::database("write the backup", &error))?;
    let version: i64 = connection
        .query_row("PRAGMA main.user_version", [], |row| row.get(0))
        .map_err(|error| StoreError::database("read the schema revision", &error))?;
    // Both are integers this crate owns, so formatting them in is safe; PRAGMA takes no
    // bound parameters.
    connection
        .execute_batch(&format!(
            "PRAGMA {ATTACHED}.user_version = {version};
             PRAGMA {ATTACHED}.application_id = {APPLICATION_ID};
             CREATE TABLE {ATTACHED}.backup_info (
                 id          INTEGER NOT NULL PRIMARY KEY CHECK (id = 1),
                 written_at  INTEGER NOT NULL,
                 device_id   TEXT NOT NULL
             ) STRICT;"
        ))
        .map_err(|error| StoreError::database("describe the backup", &error))?;
    connection
        .execute(
            &format!(
                "INSERT INTO {ATTACHED}.backup_info (id, written_at, device_id) VALUES (1, ?1, ?2)"
            ),
            rusqlite::params![sql::millis_from_instant(ENTITY, written_at)?, device_id],
        )
        .map_err(|error| StoreError::database("describe the backup", &error))?;
    Ok(BackupSummary {
        written_at,
        schema_version: version,
        accounts: live_count(connection, ATTACHED, "accounts")?,
        transactions: live_count(connection, ATTACHED, "transactions")?,
    })
}

/// Removes a partial backup after `error`, and says so if even that fails.
fn remove_partial(path: &Path, error: StoreError) -> StoreError {
    match std::fs::remove_file(path) {
        Ok(()) => error,
        Err(io) if io.kind() == std::io::ErrorKind::NotFound => error,
        Err(io) => StoreError::Database {
            operation: "back up, then remove the partial file".to_owned(),
            reason: format!("{error}; and the partial file could not be removed: {io}"),
        },
    }
}

/// Opens a backup on its own connection, proving the passphrase and the file type.
fn open_backup(path: &Path, passphrase: &str, flags: OpenFlags) -> Result<Connection, StoreError> {
    if !path.exists() {
        return Err(invalid("there is no file there"));
    }
    let connection = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|error| StoreError::database("open a backup", &error))?;
    connection
        .pragma_update(None, "key", passphrase)
        .map_err(|error| StoreError::database("apply the backup passphrase", &error))?;
    // As with the ledger, the first read is the key check.
    connection
        .query_row("SELECT count(*) FROM sqlite_schema", [], |row| {
            row.get::<_, i64>(0)
        })
        .map_err(|_| StoreError::Unreadable)?;
    let application_id: i32 = connection
        .query_row("PRAGMA application_id", [], |row| row.get(0))
        .map_err(|error| StoreError::database("read the backup's type", &error))?;
    if application_id != APPLICATION_ID {
        return Err(invalid("this file is not a Moneytrack backup"));
    }
    connection
        .execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|error| StoreError::database("enable foreign keys", &error))?;
    Ok(connection)
}

/// What an opened backup holds, refusing one from a later build.
fn summarise(backup: &Connection) -> Result<BackupSummary, StoreError> {
    let version: i64 = backup
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|error| StoreError::database("read the backup's schema revision", &error))?;
    if version > SCHEMA_VERSION {
        return Err(StoreError::SchemaTooNew {
            found: version,
            known: SCHEMA_VERSION,
        });
    }
    let millis: i64 = backup
        .query_row(
            "SELECT written_at FROM backup_info WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .map_err(|_| invalid("this file is not a Moneytrack backup"))?;
    let written_at = sql::instant_from_millis(millis)
        .map_err(|reason| StoreError::column("backup_info", 1, "written_at", reason))?;
    Ok(BackupSummary {
        written_at,
        schema_version: version,
        accounts: live_count(backup, "main", "accounts")?,
        transactions: live_count(backup, "main", "transactions")?,
    })
}

/// Rows not deleted in one table of one attached schema. Both names are this crate's own.
fn live_count(connection: &Connection, schema: &str, table: &str) -> Result<usize, StoreError> {
    let count: i64 = connection
        .query_row(
            &format!("SELECT count(*) FROM {schema}.{table} WHERE deleted_at IS NULL"),
            [],
            |row| row.get(0),
        )
        .map_err(|error| StoreError::database(format!("count the {table} in a backup"), &error))?;
    usize::try_from(count).map_err(|_| invalid("a negative count"))
}

/// Empties every ledger table and refills it from the attached backup, in one transaction.
///
/// All the deletes run before any insert: a delete that cascades would otherwise empty a
/// table already refilled. And each table is emptied before the tables it points at:
/// deferring foreign keys defers only the check, not an `ON DELETE` action, so emptying
/// `accounts` first would set every statement line's account to null and break the check
/// that a statement line has one. Foreign keys are checked at the commit, so the inserts
/// need no particular order. Columns are named, not `*`, so a column order that differs between the
/// two files cannot shift values into the wrong column.
fn replace_tables(connection: &mut Connection) -> Result<(), StoreError> {
    let tables = ledger_tables(connection)?;
    let columns = tables
        .iter()
        .map(|table| table_columns(connection, table).map(|names| (table, names)))
        .collect::<Result<Vec<_>, _>>()?;
    for (table, names) in &columns {
        let backup_names = table_columns_in(connection, ATTACHED, table)?;
        if &backup_names != names {
            return Err(invalid(&format!(
                "the backup's {table} table does not match this build's after upgrading"
            )));
        }
    }

    let transaction = connection
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|error| StoreError::database("begin a restore", &error))?;
    transaction
        .execute_batch("PRAGMA defer_foreign_keys = ON;")
        .map_err(|error| StoreError::database("defer foreign keys for a restore", &error))?;
    for table in children_first(&transaction, &tables)? {
        transaction
            .execute(&format!("DELETE FROM main.{}", quoted(&table)), [])
            .map_err(|error| {
                StoreError::database(format!("empty {table} for a restore"), &error)
            })?;
    }
    for (table, names) in &columns {
        let list = names
            .iter()
            .map(|name| quoted(name))
            .collect::<Vec<_>>()
            .join(", ");
        transaction
            .execute(
                &format!(
                    "INSERT INTO main.{table} ({list}) SELECT {list} FROM {ATTACHED}.{table}",
                    table = quoted(table)
                ),
                [],
            )
            .map_err(|error| StoreError::database(format!("restore {table}"), &error))?;
    }
    transaction
        .commit()
        .map_err(|error| StoreError::database("commit a restore", &error))
}

/// [tables] in an order that empties each one before any table it points at, read from the
/// schema's own foreign keys so a table added later takes its place without a list to
/// update. A table pointing at itself (a category's parent) empties in one statement.
///
/// # Errors
/// [`StoreError::Invalid`] for tables that point at each other in a ring, which no order
/// can empty without firing an action; or a database error reading the schema.
fn children_first(connection: &Connection, tables: &[String]) -> Result<Vec<String>, StoreError> {
    let mut statement = connection
        .prepare(
            "SELECT DISTINCT m.name, f.\"table\"
             FROM main.sqlite_schema AS m, pragma_foreign_key_list(m.name) AS f
             WHERE m.type = 'table' AND f.\"table\" <> m.name",
        )
        .map_err(|error| StoreError::database("read the ledger's foreign keys", &error))?;
    let references = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| StoreError::database("read the ledger's foreign keys", &error))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| StoreError::database("read a foreign key", &error))?;

    let mut left: Vec<&String> = tables.iter().collect();
    let mut order = Vec::with_capacity(tables.len());
    while !left.is_empty() {
        // A table is free once no table still to be emptied points at it.
        let free = left.iter().position(|candidate| {
            !references.iter().any(|(child, parent)| {
                // SQLite keeps a REFERENCES name as written, so `Accounts` must still count.
                parent.eq_ignore_ascii_case(candidate)
                    && !child.eq_ignore_ascii_case(candidate)
                    && left.iter().any(|it| it.eq_ignore_ascii_case(child))
            })
        });
        let Some(at) = free else {
            return Err(invalid("the ledger's tables point at each other in a ring"));
        };
        order.push(left.remove(at).clone());
    }
    Ok(order)
}

/// The ledger's own tables, less the ones a restore keeps.
fn ledger_tables(connection: &Connection) -> Result<Vec<String>, StoreError> {
    let mut statement = connection
        .prepare(
            "SELECT name FROM main.sqlite_schema
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .map_err(|error| StoreError::database("list the ledger's tables", &error))?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| StoreError::database("list the ledger's tables", &error))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| StoreError::database("read a table name", &error))?;
    Ok(names
        .into_iter()
        .filter(|name| {
            !KEPT_ON_RESTORE.contains(&name.as_str()) && !BACKUP_ONLY.contains(&name.as_str())
        })
        .collect())
}

fn table_columns(connection: &Connection, table: &str) -> Result<Vec<String>, StoreError> {
    table_columns_in(connection, "main", table)
}

/// A table's columns in order. An empty list means the table is not there.
fn table_columns_in(
    connection: &Connection,
    schema: &str,
    table: &str,
) -> Result<Vec<String>, StoreError> {
    let mut statement = connection
        .prepare(&format!("PRAGMA {schema}.table_info({})", quoted(table)))
        .map_err(|error| StoreError::database(format!("read the columns of {table}"), &error))?;
    statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|error| StoreError::database(format!("read the columns of {table}"), &error))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| StoreError::database(format!("read a column of {table}"), &error))
}

/// An identifier quoted for SQL. The names come from this schema, not from input; quoting
/// keeps that true even if one ever held a quote.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ledger_empties_every_table_before_the_ones_it_points_at() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate::migrate(&mut connection).unwrap();
        let tables = ledger_tables(&connection).unwrap();

        let order = children_first(&connection, &tables).unwrap();

        assert_eq!(order.len(), tables.len());
        let at = |name: &str| order.iter().position(|it| it == name).unwrap();
        for child in [
            "inbox_items",
            "transactions",
            "recurring",
            "import_mappings",
        ] {
            assert!(
                at(child) < at("accounts"),
                "{child} before accounts in {order:?}"
            );
        }
        for child in ["inbox_items", "transactions", "budgets", "category_rules"] {
            assert!(
                at(child) < at("categories"),
                "{child} before categories in {order:?}"
            );
        }
        assert!(at("transactions") < at("recurring"));
        assert!(at("attachments") < at("transactions"));
    }

    #[test]
    fn a_backup_left_attached_is_let_go_before_the_next_one() {
        let directory = tempfile::TempDir::new().unwrap();
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        let connection = Connection::open_in_memory().unwrap();
        attach(
            &connection,
            first.to_str().unwrap(),
            "correct horse battery",
        )
        .unwrap();

        attach(
            &connection,
            second.to_str().unwrap(),
            "correct horse battery",
        )
        .unwrap();

        let file: String = connection
            .query_row(
                "SELECT file FROM pragma_database_list WHERE name = ?1",
                [ATTACHED],
                |row| row.get(0),
            )
            .unwrap();
        assert!(file.ends_with("second"), "{file}");
    }

    #[test]
    fn a_reference_written_in_another_case_still_orders_the_tables() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE accounts (id TEXT PRIMARY KEY);
                 CREATE TABLE lines (id TEXT PRIMARY KEY, account_id TEXT REFERENCES Accounts (id));",
            )
            .unwrap();

        let order =
            children_first(&connection, &["accounts".to_owned(), "lines".to_owned()]).unwrap();

        assert_eq!(order, ["lines", "accounts"]);
    }

    #[test]
    fn tables_pointing_at_each_other_in_a_ring_are_refused() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE a (id TEXT PRIMARY KEY, b_id TEXT REFERENCES b (id));
                 CREATE TABLE b (id TEXT PRIMARY KEY, a_id TEXT REFERENCES a (id));",
            )
            .unwrap();

        let refused = children_first(&connection, &["a".to_owned(), "b".to_owned()]).unwrap_err();

        assert!(matches!(refused, StoreError::Invalid { .. }), "{refused:?}");
    }

    #[test]
    fn a_passphrase_is_measured_in_characters_not_bytes() {
        assert!(checked_passphrase("123456789").is_err());
        assert!(checked_passphrase("1234567890").is_ok());
        // Ten characters, twenty bytes.
        assert!(checked_passphrase("ɛɛɛɛɛɛɛɛɛɛ").is_ok());
        assert!(checked_passphrase(&"a".repeat(MAX_PASSPHRASE_CHARS + 1)).is_err());
    }

    #[test]
    fn one_word_typed_two_ways_is_one_passphrase() {
        let composed = "caf\u{e9} au lait";
        let decomposed = "cafe\u{301} au lait";
        assert_ne!(composed, decomposed);
        assert_eq!(normalised(composed), normalised(decomposed));
    }

    #[test]
    fn identifiers_are_quoted_whatever_they_hold() {
        assert_eq!(quoted("accounts"), "\"accounts\"");
        assert_eq!(quoted("a\"b"), "\"a\"\"b\"");
    }
}
