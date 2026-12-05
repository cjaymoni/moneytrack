//! Backing up to a passphrase-encrypted file and restoring from one.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::{FixedClock, NOW, other_key, spend, store, wallet};
use mt_store::{
    BackupSummary, Change, ChangeObserver, MIN_PASSPHRASE_CHARS, SCHEMA_VERSION, Store, StoreError,
    Table, inspect_backup,
};
use tempfile::TempDir;

const PASSPHRASE: &str = "correct horse battery";

/// A second phone: its own directory, its own key, its own device id.
fn other_phone() -> (Store, TempDir) {
    let directory = TempDir::new().unwrap();
    let store = Store::open_with(
        &directory.path().join("ledger.db"),
        &other_key(),
        FixedClock::at(NOW),
    )
    .unwrap();
    (store, directory)
}

fn backup_path(directory: &TempDir) -> PathBuf {
    directory.path().join("moneytrack.backup")
}

/// A ledger with something in every kind of table a person fills.
fn filled() -> (Store, TempDir) {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let account = store.create_account(&wallet(10_000)).unwrap();
    store.record_transaction(&spend(account.id, 500)).unwrap();
    store.record_transaction(&spend(account.id, 700)).unwrap();
    (store, directory)
}

/// Opens a backup file directly, as SQLCipher would with the passphrase.
fn raw_backup(path: &Path) -> rusqlite::Connection {
    let connection = rusqlite::Connection::open(path).unwrap();
    connection.pragma_update(None, "key", PASSPHRASE).unwrap();
    connection
}

#[derive(Default)]
struct Recorder(Mutex<Vec<Change>>);

impl ChangeObserver for Recorder {
    fn changed(&self, change: &Change) {
        self.0.lock().unwrap().push(change.clone());
    }
}

// --------------------------------------------------------------------------- round trip ----

#[test]
fn a_backup_restores_onto_another_phone_which_stays_itself() {
    let (phone, directory) = filled();
    let path = backup_path(&directory);

    let written = phone.back_up(&path, PASSPHRASE).unwrap();
    assert_eq!(
        written,
        BackupSummary {
            written_at: NOW,
            schema_version: SCHEMA_VERSION,
            accounts: 1,
            transactions: 2
        }
    );

    let (other, _other_directory) = other_phone();
    let recorder = Arc::new(Recorder::default());
    other.subscribe(recorder.clone()).unwrap();
    let restored = other.restore(&path, PASSPHRASE).unwrap();

    assert_eq!(restored, written);
    assert_eq!(other.accounts().unwrap(), phone.accounts().unwrap());
    assert_eq!(other.transactions().unwrap(), phone.transactions().unwrap());
    assert_eq!(other.categories().unwrap(), phone.categories().unwrap());
    assert_ne!(
        other.device_id(),
        phone.device_id(),
        "a restored phone keeps its own id"
    );
    let changes = recorder.0.lock().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].tables, Table::ALL.to_vec());
}

#[test]
fn a_restore_replaces_what_the_phone_held_and_the_ledger_carries_on() {
    let (phone, directory) = filled();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    let (other, other_directory) = other_phone();
    let own = other.create_account(&wallet(1)).unwrap();
    other.record_transaction(&spend(own.id, 1)).unwrap();

    other.restore(&path, PASSPHRASE).unwrap();

    assert_eq!(other.accounts().unwrap(), phone.accounts().unwrap());
    assert!(
        other
            .transactions()
            .unwrap()
            .iter()
            .all(|row| row.account_id != own.id)
    );
    // Still the phone's own ledger, under its own key, and it takes new rows.
    let account = other.accounts().unwrap()[0].id;
    other.record_transaction(&spend(account, 900)).unwrap();
    let device = other.device_id();
    drop(other);
    let reopened = Store::open(&other_directory.path().join("ledger.db"), &other_key()).unwrap();
    assert_eq!(reopened.transactions().unwrap().len(), 3);
    assert_eq!(reopened.device_id(), device);
}

#[test]
fn inspecting_a_backup_reads_it_and_changes_nothing() {
    let (phone, directory) = filled();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    let before = std::fs::read(&path).unwrap();

    let summary = inspect_backup(&path, PASSPHRASE).unwrap();

    assert_eq!((summary.accounts, summary.transactions), (1, 2));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn an_empty_ledger_backs_up_and_restores_as_empty() {
    let (phone, directory) = store();
    let path = backup_path(&directory);
    assert_eq!(phone.back_up(&path, PASSPHRASE).unwrap().accounts, 0);
    let (other, _d) = filled();

    other.restore(&path, PASSPHRASE).unwrap();

    assert!(other.accounts().unwrap().is_empty());
    assert!(other.transactions().unwrap().is_empty());
}

// ----------------------------------------------------------------------- passphrases ----

#[test]
fn a_short_passphrase_is_refused_and_nothing_is_written() {
    let (phone, directory) = filled();
    let path = backup_path(&directory);
    let short = "a".repeat(MIN_PASSPHRASE_CHARS - 1);

    let error = phone.back_up(&path, &short).unwrap_err();

    assert!(
        matches!(
            error,
            StoreError::Invalid {
                entity: "passphrase",
                ..
            }
        ),
        "{error:?}"
    );
    assert!(!path.exists());
}

#[test]
fn the_wrong_passphrase_opens_nothing_and_changes_nothing() {
    let (phone, directory) = filled();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    let (other, _d) = other_phone();
    let own = other.create_account(&wallet(1)).unwrap();

    assert!(matches!(
        inspect_backup(&path, "wrong horse battery"),
        Err(StoreError::Unreadable)
    ));
    assert!(matches!(
        other.restore(&path, "wrong horse battery"),
        Err(StoreError::Unreadable)
    ));
    assert_eq!(other.accounts().unwrap()[0].id, own.id);
}

#[test]
fn the_same_words_typed_on_two_keyboards_open_the_same_backup() {
    let (phone, directory) = filled();
    let path = backup_path(&directory);
    phone.back_up(&path, "caf\u{e9} au lait please").unwrap();

    let summary = inspect_backup(&path, "cafe\u{301} au lait please").unwrap();

    assert_eq!(summary.transactions, 2);
}

// --------------------------------------------------------------------- refused files ----

#[test]
fn a_backup_never_overwrites_a_file() {
    let (phone, directory) = filled();
    let path = backup_path(&directory);
    std::fs::write(&path, b"something precious").unwrap();

    let error = phone.back_up(&path, PASSPHRASE).unwrap_err();

    assert!(
        matches!(
            error,
            StoreError::Invalid {
                entity: "backup",
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"something precious");
}

#[test]
fn a_file_that_is_not_a_backup_is_refused() {
    let (phone, directory) = filled();
    let (other, _d) = other_phone();

    // Missing.
    let missing = directory.path().join("nothing-here");
    assert!(matches!(
        inspect_backup(&missing, PASSPHRASE),
        Err(StoreError::Invalid { .. })
    ));
    // Not a database at all: indistinguishable from a wrong passphrase.
    let text = directory.path().join("notes.txt");
    std::fs::write(&text, "hello, this is not a ledger at all, not even close").unwrap();
    assert!(matches!(
        other.restore(&text, PASSPHRASE),
        Err(StoreError::Unreadable)
    ));
    // The ledger file itself, which is under a raw key, not a passphrase.
    let ledger = directory.path().join("ledger.db");
    assert!(matches!(
        inspect_backup(&ledger, PASSPHRASE),
        Err(StoreError::Unreadable)
    ));
    // A database the passphrase opens, but not one of ours.
    let foreign = directory.path().join("foreign.db");
    raw_backup(&foreign)
        .execute_batch("CREATE TABLE notes (body TEXT);")
        .unwrap();
    let error = other.restore(&foreign, PASSPHRASE).unwrap_err();
    assert!(
        matches!(
            error,
            StoreError::Invalid {
                entity: "backup",
                ..
            }
        ),
        "{error:?}"
    );
    drop(phone);
}

#[test]
fn a_backup_from_a_newer_build_is_refused_and_the_ledger_kept() {
    let (phone, directory) = filled();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    raw_backup(&path)
        .execute_batch(&format!("PRAGMA user_version = {};", SCHEMA_VERSION + 1))
        .unwrap();
    let (other, _d) = other_phone();
    let own = other.create_account(&wallet(1)).unwrap();

    let error = other.restore(&path, PASSPHRASE).unwrap_err();

    assert!(
        matches!(error, StoreError::SchemaTooNew { .. }),
        "{error:?}"
    );
    assert!(matches!(
        inspect_backup(&path, PASSPHRASE),
        Err(StoreError::SchemaTooNew { .. })
    ));
    assert_eq!(other.accounts().unwrap()[0].id, own.id);
}

#[test]
fn a_tampered_backup_is_refused() {
    let (phone, directory) = filled();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    // Past the first page, which holds the salt: a page whose authentication fails.
    let at = bytes.len() - 100;
    bytes[at] ^= 0xFF;
    std::fs::write(&path, bytes).unwrap();
    let (other, _d) = other_phone();
    let own = other.create_account(&wallet(1)).unwrap();

    assert!(other.restore(&path, PASSPHRASE).is_err());
    assert_eq!(other.accounts().unwrap()[0].id, own.id);
}

#[test]
fn a_restore_that_fails_part_way_leaves_the_ledger_as_it_was() {
    let (phone, directory) = filled();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    // Rows whose account is gone: the copy runs, and the commit's foreign key check fails.
    raw_backup(&path)
        .execute_batch("PRAGMA foreign_keys = OFF; DELETE FROM accounts;")
        .unwrap();
    let (other, _d) = other_phone();
    let own = other.create_account(&wallet(1)).unwrap();
    other.record_transaction(&spend(own.id, 1)).unwrap();

    let error = other.restore(&path, PASSPHRASE).unwrap_err();

    assert!(matches!(error, StoreError::Database { .. }), "{error:?}");
    assert_eq!(other.accounts().unwrap()[0].id, own.id);
    assert_eq!(other.transactions().unwrap().len(), 1);
}

// ------------------------------------------------------------------------- upgrading ----

#[test]
fn a_backup_from_an_older_build_is_brought_up_to_date_as_it_is_restored() {
    let directory = TempDir::new().unwrap();
    let path = backup_path(&directory);
    // What a revision-1 build would have written: the first schema, one account, described.
    let old = raw_backup(&path);
    old.execute_batch(include_str!("../../../db/sqlite/0001_init.sql"))
        .unwrap();
    old.execute_batch(
        "PRAGMA application_id = 1297370178;
         CREATE TABLE backup_info (id INTEGER NOT NULL PRIMARY KEY CHECK (id = 1),
             written_at INTEGER NOT NULL, device_id TEXT NOT NULL) STRICT;
         INSERT INTO backup_info VALUES (1, 1763197200000, '01900000-0000-7000-8000-000000000001');
         INSERT INTO accounts (id, name, kind, currency, opening_balance_minor, sort_order,
             created_at, updated_at, device_id)
         VALUES ('01900000-0000-7000-8000-0000000000aa', 'Old wallet', 'momo', 'GHS', 0, 0,
             1763197200000, 1763197200000, '01900000-0000-7000-8000-000000000001');",
    )
    .unwrap();
    drop(old);
    assert_eq!(inspect_backup(&path, PASSPHRASE).unwrap().schema_version, 1);
    let (other, _d) = other_phone();

    let restored = other.restore(&path, PASSPHRASE).unwrap();

    assert_eq!(
        restored.schema_version, 1,
        "the summary says what was written"
    );
    assert_eq!(other.accounts().unwrap()[0].name, "Old wallet");
    let account = other.accounts().unwrap()[0].id;
    assert_eq!(
        other.import_mapping(account).unwrap(),
        None,
        "revision 2's table is there, empty"
    );
}

#[test]
fn a_database_that_looks_like_a_backup_but_is_not_marked_as_one_is_refused() {
    let (phone, directory) = filled();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    raw_backup(&path)
        .execute_batch("PRAGMA application_id = 0;")
        .unwrap();
    let (other, _d) = other_phone();
    let own = other.create_account(&wallet(1)).unwrap();

    let error = other.restore(&path, PASSPHRASE).unwrap_err();

    assert!(
        matches!(
            error,
            StoreError::Invalid {
                entity: "backup",
                ..
            }
        ),
        "{error:?}"
    );
    assert!(matches!(
        inspect_backup(&path, PASSPHRASE),
        Err(StoreError::Invalid { .. })
    ));
    assert_eq!(other.accounts().unwrap()[0].id, own.id);
}
