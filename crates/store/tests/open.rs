//! Opening a database: the key, the schema, and the two refusals.

#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{FixedClock, NOW, key, other_key, store, wallet};
use mt_store::{KEY_LEN, SCHEMA_VERSION, Store, StoreError};
use tempfile::TempDir;

#[test]
fn a_new_file_gets_the_schema_and_a_device_id() {
    let (store, _directory) = store();

    assert_eq!(store.accounts().unwrap(), Vec::new());
    assert_ne!(store.device_id().to_string(), String::new());
}

#[test]
fn reopening_keeps_the_device_id_and_the_rows() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("ledger.db");

    let (device_id, account_id) = {
        let store = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap();
        let account = store.create_account(&wallet(10_000)).unwrap();
        (store.device_id(), account.id)
    };

    let reopened = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap();

    assert_eq!(reopened.device_id(), device_id);
    assert_eq!(reopened.account(account_id).unwrap().id, account_id);
}

#[test]
fn the_wrong_key_is_refused_rather_than_opening_an_empty_ledger() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("ledger.db");
    {
        let store = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap();
        store.create_account(&wallet(10_000)).unwrap();
    }

    let error = Store::open_with(&path, &other_key(), FixedClock::at(NOW)).unwrap_err();

    assert_eq!(error, StoreError::Unreadable);
}

#[test]
fn the_file_on_disk_is_not_a_readable_database() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("ledger.db");
    {
        let store = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap();
        store.create_account(&wallet(10_000)).unwrap();
    }

    // Plain SQLite, no key: the point of encrypting at rest is that this fails.
    let plain = rusqlite::Connection::open(&path).unwrap();
    let read = plain.query_row("SELECT count(*) FROM sqlite_schema", [], |row| {
        row.get::<_, i64>(0)
    });

    assert!(read.is_err(), "the database opened without the key");
}

#[test]
fn a_key_of_the_wrong_length_is_refused_before_the_file_is_touched() {
    let directory = TempDir::new().unwrap();

    let error = Store::open_with(
        &directory.path().join("ledger.db"),
        b"too short",
        FixedClock::at(NOW),
    )
    .unwrap_err();

    assert_eq!(
        error,
        StoreError::KeyLength {
            expected: KEY_LEN,
            supplied: 9,
        }
    );
    assert!(
        !directory.path().join("ledger.db").exists(),
        "a refused key still created the file"
    );
}

#[test]
fn a_database_from_a_newer_build_is_refused() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("ledger.db");
    {
        let _store = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap();
    }
    age_forward(&path, SCHEMA_VERSION + 1);

    let error = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap_err();

    assert_eq!(
        error,
        StoreError::SchemaTooNew {
            found: SCHEMA_VERSION + 1,
            known: SCHEMA_VERSION,
        }
    );
}

#[test]
fn opening_an_existing_database_twice_does_not_run_the_schema_again() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("ledger.db");

    let first = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap();
    let account = first.create_account(&wallet(10_000)).unwrap();
    drop(first);

    let second = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap();

    assert_eq!(second.accounts().unwrap().len(), 1);
    assert_eq!(
        second.accounts().unwrap().first().map(|row| row.id),
        Some(account.id)
    );
}

#[test]
fn a_ledger_from_the_first_schema_is_upgraded_and_keeps_its_rows() {
    // A phone that already holds a ledger was built at revision 1. Opening it with this build
    // must bring it up to date, in place, without losing a row.
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("ledger.db");
    let account = "0a000000-0000-7000-8000-000000000001";
    let device = "0d000000-0000-7000-8000-000000000001";
    {
        let connection = keyed(&path);
        connection
            .execute_batch(include_str!("../../../db/sqlite/0001_init.sql"))
            .unwrap();
        connection
            .execute_batch(&format!(
                "INSERT INTO accounts (id, name, kind, currency, created_at, updated_at, device_id)
                 VALUES ('{account}', 'MoMo', 'momo', 'GHS', 0, 0, '{device}');
                 INSERT INTO transactions (id, account_id, direction, amount_minor, currency,
                     booked_at, label, status, source, created_at, updated_at, device_id)
                 VALUES ('07000000-0000-7000-8000-000000000001', '{account}', 'out', 2000, 'GHS',
                     0, 'Trotro', 'confirmed', 'manual', 0, 0, '{device}');
                 INSERT INTO inbox_items (id, source, received_at, fingerprint, direction,
                     amount_minor, currency, booked_at, label, created_at, updated_at, device_id)
                 VALUES ('0e100000-0000-7000-8000-000000000001', 'sms', 0, 'fp-1', 'out', 2000,
                     'GHS', 0, 'Payment to SHOPRITE', 0, 0, '{device}');"
            ))
            .unwrap();
        assert_eq!(user_version(&connection), 1);
    }

    let store = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap();

    let accounts = store.accounts().unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts.first().unwrap().id.to_string(), account);
    assert_eq!(store.transactions().unwrap().len(), 1);
    drop(store);

    let connection = keyed(&path);
    assert_eq!(user_version(&connection), SCHEMA_VERSION);
    let (source, import_id, line_no): (String, Option<String>, Option<i64>) = connection
        .query_row(
            "SELECT source, import_id, line_no FROM inbox_items",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((source.as_str(), import_id, line_no), ("sms", None, None));
    let mappings: i64 = connection
        .query_row("SELECT count(*) FROM import_mappings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mappings, 0);
}

#[test]
fn a_new_file_is_created_at_the_current_schema() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("ledger.db");
    drop(Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap());

    assert_eq!(user_version(&keyed(&path)), SCHEMA_VERSION);
}

/// A plain connection to an encrypted test file, unlocked with the test key.
fn keyed(path: &std::path::Path) -> rusqlite::Connection {
    let connection = rusqlite::Connection::open(path).unwrap();
    let hex: String = key().iter().map(|byte| format!("{byte:02x}")).collect();
    connection
        .execute_batch(&format!("PRAGMA key = \"x'{hex}'\";"))
        .unwrap();
    connection
}

fn user_version(connection: &rusqlite::Connection) -> i64 {
    connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

/// Stamps a schema version onto an existing file, as a later build would have left it.
fn age_forward(path: &std::path::Path, version: i64) {
    let connection = rusqlite::Connection::open(path).unwrap();
    let hex: String = key().iter().map(|byte| format!("{byte:02x}")).collect();
    connection
        .execute_batch(&format!(
            "PRAGMA key = \"x'{hex}'\"; PRAGMA user_version = {version};"
        ))
        .unwrap();
}
