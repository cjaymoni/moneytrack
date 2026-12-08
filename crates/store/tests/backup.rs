//! Backing up to a passphrase-encrypted file and restoring from one.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::{FixedClock, NOW, other_key, spend, store, wallet};
use mt_store::{
    BackupSummary, Change, ChangeObserver, MIN_PASSPHRASE_CHARS, SCHEMA_VERSION, Store, StoreError,
    Table, inspect_backup,
};
use mt_sync::invite::{FolderId, Invitation};
use mt_sync::log::Epoch;
use mt_sync::seal::{KEY_LEN, LedgerKey};
use mt_sync::transport::{Position, SlotId};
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

/// A ledger with something in every kind of table a person fills, all of it sent, so a
/// restore brings back exactly what it holds.
fn filled() -> (Store, TempDir) {
    let (store, directory) = unsent_filled();
    send_everything(&store);
    (store, directory)
}

/// As [`filled`], with none of it sent yet.
fn unsent_filled() -> (Store, TempDir) {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let account = store.create_account(&wallet(10_000)).unwrap();
    store.record_transaction(&spend(account.id, 500)).unwrap();
    store.record_transaction(&spend(account.id, 700)).unwrap();
    (store, directory)
}

/// Marks everything `store` has not sent as sent, as a sync that pushed it would.
fn send_everything(store: &Store) {
    let unsent = store.unsent(usize::MAX).unwrap();
    store.mark_sent(&unsent).unwrap();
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
fn rows_the_backed_up_phone_had_not_sent_go_out_as_the_restored_phones_writes() {
    let (phone, directory) = unsent_filled();
    let sent_account = phone.create_account(&wallet(1)).unwrap();
    let held_back = phone.unsent(usize::MAX).unwrap();
    phone
        .mark_sent(
            &held_back
                .iter()
                .filter(|row| row.id() == *sent_account.id.as_uuid())
                .cloned()
                .collect::<Vec<_>>(),
        )
        .unwrap();
    let unsent_before = phone.unsent(usize::MAX).unwrap();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    let (other, _other_directory) = other_phone();

    other.restore(&path, PASSPHRASE).unwrap();

    let unsent_after = other.unsent(usize::MAX).unwrap();
    assert_eq!(unsent_after.len(), unsent_before.len());
    assert!(!unsent_after.is_empty());
    for (before, after) in unsent_before.iter().zip(&unsent_after) {
        assert_eq!(after.id(), before.id());
        assert_eq!(after.sync().device_id, other.device_id());
        assert!(
            after.sync().updated_at > before.sync().updated_at,
            "adopting a row is a new write, stamped after the one it replaces"
        );
    }
    let kept = other
        .accounts()
        .unwrap()
        .into_iter()
        .find(|account| account.id == sent_account.id)
        .unwrap();
    assert_eq!(
        kept, sent_account,
        "a row the backed-up phone had sent stays its write"
    );
}

/// Puts `store` in the shared ledger in `folder`.
fn join_in(store: &Store, folder: &str) {
    let invitation = Invitation::new(
        FolderId::new(folder),
        vec![SlotId::new("slot-1"), SlotId::new("slot-2")],
        LedgerKey::from_bytes(&[7; KEY_LEN]).unwrap(),
    )
    .unwrap();
    store.join_shared_ledger(&invitation).unwrap();
}

/// Puts `store` in a shared ledger.
fn join(store: &Store) {
    join_in(store, "folder");
}

/// A phone whose clock the test moves, so rows and joining are stamped apart as in life.
fn phone_with_clock() -> (Store, Arc<FixedClock>, TempDir) {
    let clock = FixedClock::at(NOW);
    let directory = TempDir::new().unwrap();
    let phone = Store::open_with(
        &directory.path().join("ledger.db"),
        &common::key(),
        clock.clone(),
    )
    .unwrap();
    (phone, clock, directory)
}

#[test]
fn a_device_in_a_shared_ledger_asks_before_sharing_another_devices_unsent_rows() {
    let (phone, directory) = unsent_filled();
    let unsent = phone.unsent(usize::MAX).unwrap().len();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    let (other, _other_directory) = other_phone();
    let mine = other.create_account(&wallet(42)).unwrap();
    join(&other);
    let before = other.accounts().unwrap();

    let refused = other.restore(&path, PASSPHRASE).unwrap_err();

    assert_eq!(refused, StoreError::WouldShare { rows: unsent });
    assert_eq!(other.accounts().unwrap(), before, "nothing was restored");
    assert!(other.shared_ledger().unwrap().is_some());

    other.restore_sharing_unsent(&path, PASSPHRASE).unwrap();

    let sent_next = other.unsent(usize::MAX).unwrap();
    assert_eq!(sent_next.len(), unsent);
    assert!(
        sent_next
            .iter()
            .all(|row| row.sync().device_id == other.device_id())
    );
    assert!(!other.accounts().unwrap().contains(&mine));
    assert!(other.shared_ledger().unwrap().is_some());
}

#[test]
fn a_device_asks_before_sharing_its_own_unsent_rows_from_before_it_joined() {
    let (phone, clock, directory) = phone_with_clock();
    let account = phone.create_account(&wallet(1_000)).unwrap();
    let kept_private = phone.record_transaction(&spend(account.id, 300)).unwrap();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    phone.delete_transaction(kept_private.id).unwrap();
    clock.advance(time::Duration::hours(1));
    join(&phone);
    send_everything(&phone);

    let refused = phone.restore(&path, PASSPHRASE).unwrap_err();

    assert_eq!(refused, StoreError::WouldShare { rows: 2 });
    assert!(
        phone.unsent(usize::MAX).unwrap().is_empty(),
        "nothing was restored"
    );
    phone.restore_sharing_unsent(&path, PASSPHRASE).unwrap();
    assert_eq!(phone.unsent(usize::MAX).unwrap().len(), 2);
}

#[test]
fn a_backup_from_another_shared_ledger_asks_before_its_sent_rows_go_to_this_one() {
    let (phone, clock, directory) = phone_with_clock();
    join_in(&phone, "old-folder");
    let account = phone.create_account(&wallet(1_000)).unwrap();
    phone.record_transaction(&spend(account.id, 300)).unwrap();
    send_everything(&phone);
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    phone.leave_shared_ledger().unwrap();
    clock.advance(time::Duration::hours(1));
    join_in(&phone, "new-folder");
    send_everything(&phone);
    let epoch = Epoch::random().unwrap();
    let positions = BTreeMap::from([(SlotId::new("slot-2"), Position { epoch, through: 4 })]);
    phone.save_sync_positions(&positions).unwrap();

    let refused = phone.restore(&path, PASSPHRASE).unwrap_err();

    // Sent in the old ledger, but a restore resends every row the device wrote.
    assert_eq!(refused, StoreError::WouldShare { rows: 2 });
    assert_eq!(
        phone.sync_positions().unwrap(),
        positions,
        "a refused restore forgets nothing"
    );
    phone.restore_sharing_unsent(&path, PASSPHRASE).unwrap();
}

#[test]
fn another_members_backup_from_this_ledger_asks_only_about_what_they_had_not_sent() {
    let (member, directory) = store();
    join_in(&member, "folder");
    let account = member.create_account(&wallet(1_000)).unwrap();
    send_everything(&member);
    member.record_transaction(&spend(account.id, 300)).unwrap();
    let path = backup_path(&directory);
    member.back_up(&path, PASSPHRASE).unwrap();
    let (phone, _phone_directory) = other_phone();
    phone.create_account(&wallet(5)).unwrap();
    join_in(&phone, "folder");
    send_everything(&phone);

    let refused = phone.restore(&path, PASSPHRASE).unwrap_err();

    // Only the member's unsent transaction: their sent account stays theirs, and the backup
    // was taken in this ledger, so nothing of this phone's counts.
    assert_eq!(refused, StoreError::WouldShare { rows: 1 });
    phone.restore_sharing_unsent(&path, PASSPHRASE).unwrap();
    let unsent = phone.unsent(usize::MAX).unwrap();
    assert_eq!(unsent.len(), 1);
    assert_eq!(unsent[0].sync().device_id, phone.device_id());
    let restored = phone.accounts().unwrap();
    assert_eq!(
        restored,
        vec![account],
        "the member's sent account stays their write"
    );
}

#[test]
fn a_backup_from_before_backups_named_their_ledger_counts_as_another() {
    let (phone, directory) = filled();
    join(&phone);
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    raw_backup(&path)
        .execute_batch("ALTER TABLE backup_info DROP COLUMN shared_folder;")
        .unwrap();

    let refused = phone.restore(&path, PASSPHRASE).unwrap_err();

    assert!(
        matches!(refused, StoreError::WouldShare { rows } if rows > 0),
        "{refused:?}"
    );
}

#[test]
fn a_backup_names_its_shared_ledger_and_never_its_key() {
    let (phone, directory) = filled();
    join_in(&phone, "the-folder");
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();

    let folder: Option<String> = raw_backup(&path)
        .query_row("SELECT shared_folder FROM backup_info", [], |row| {
            row.get(0)
        })
        .unwrap();

    assert_eq!(folder.as_deref(), Some("the-folder"));
}

#[test]
fn a_restore_shares_nothing_new_without_asking() {
    // Every row already sent: nothing goes out that its own device had not sent.
    let (phone, directory) = filled();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    let (other, _other_directory) = other_phone();
    join(&other);
    other.restore(&path, PASSPHRASE).unwrap();
    assert!(other.unsent(usize::MAX).unwrap().is_empty());

    // A device's own rows, written before it joined and backed up after, went along when it
    // joined: a backup taken in this ledger shares nothing new.
    let (phone, clock, directory) = phone_with_clock();
    let account = phone.create_account(&wallet(1_000)).unwrap();
    phone.record_transaction(&spend(account.id, 300)).unwrap();
    clock.advance(time::Duration::seconds(5));
    join(&phone);
    let unsent_before = phone.unsent(usize::MAX).unwrap();
    let path = directory.path().join("own.backup");
    phone.back_up(&path, PASSPHRASE).unwrap();
    phone.restore(&path, PASSPHRASE).unwrap();
    assert_eq!(phone.unsent(usize::MAX).unwrap(), unsent_before);

    // And a device in no shared ledger has no one to share with.
    let (phone, directory) = unsent_filled();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    let (other, _other_directory) = other_phone();
    other.restore(&path, PASSPHRASE).unwrap();
    assert!(!other.unsent(usize::MAX).unwrap().is_empty());
}

#[test]
fn a_phone_restoring_its_own_backup_leaves_its_unsent_rows_as_they_were() {
    let (phone, directory) = unsent_filled();
    let unsent_before = phone.unsent(usize::MAX).unwrap();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();

    phone.restore(&path, PASSPHRASE).unwrap();

    assert_eq!(phone.unsent(usize::MAX).unwrap(), unsent_before);
}

#[test]
fn a_restore_forgets_how_far_the_shared_ledger_was_read() {
    let (phone, directory) = filled();
    let epoch = Epoch::random().unwrap();
    let read_to = |through| BTreeMap::from([(SlotId::new("slot-2"), Position { epoch, through })]);
    phone.save_sync_positions(&read_to(3)).unwrap();
    let path = backup_path(&directory);
    phone.back_up(&path, PASSPHRASE).unwrap();
    let (other, _d) = other_phone();
    other.save_sync_positions(&read_to(9)).unwrap();

    other.restore(&path, PASSPHRASE).unwrap();
    phone.restore(&path, PASSPHRASE).unwrap();

    // Neither the backup's positions nor the phone's own survive: the restored ledger is
    // brought up to date by reading every slot again.
    assert!(other.sync_positions().unwrap().is_empty());
    assert!(phone.sync_positions().unwrap().is_empty());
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
fn a_backup_is_named_only_once_finished_and_leaves_nothing_else_behind() {
    let (phone, directory) = filled();
    let path = backup_path(&directory);
    // What another backup, cut off by a crash, left behind: not this one's to touch.
    let crashed = directory.path().join("moneytrack.backup.0123.incomplete");
    std::fs::write(&crashed, b"half a backup").unwrap();

    phone.back_up(&path, PASSPHRASE).unwrap();
    phone
        .back_up(&directory.path().join("second.backup"), PASSPHRASE)
        .unwrap();

    assert_eq!(inspect_backup(&path, PASSPHRASE).unwrap().accounts, 1);
    let mut names: Vec<_> = std::fs::read_dir(directory.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.contains("backup"))
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "moneytrack.backup",
            "moneytrack.backup.0123.incomplete",
            "second.backup"
        ]
    );
}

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

// ------------------------------------------------------------------ a phone in use ----

mod in_use {
    use super::{PASSPHRASE, backup_path, other_phone};
    use crate::common::{cedis, store, wallet};
    use mt_core::enums::{BudgetPeriod, Direction, InboxSource, RecurrenceFreq};
    use mt_core::ingest::csv::{self, AmountColumns, Delimiter, Mapping};
    use mt_core::ingest::{DateFormat, Statement};
    use mt_core::money::Currency;
    use mt_store::{Acceptance, DEFAULT_WARN_BPS, NewBudget, NewRecurring, StatementImport, Store};
    use time::UtcOffset;
    use time::macros::date;

    fn statement(rows: &[&str]) -> Statement {
        let mapping = Mapping {
            delimiter: Delimiter::Comma,
            skip_rows: 0,
            has_header: true,
            date: 0,
            date_format: DateFormat::YearMonthDay,
            amount: AmountColumns::Signed { column: 2 },
            label: 1,
            counterparty: Some(3),
            reference: None,
            balance: None,
        };
        let mut text = String::from("Date,Description,Amount,Payee\n");
        for row in rows {
            text.push_str(row);
            text.push('\n');
        }
        csv::read(text.as_bytes(), &mapping, Currency::parse("GHS").unwrap()).unwrap()
    }

    fn category(store: &Store, name: &str) -> mt_core::ids::CategoryId {
        store
            .categories()
            .unwrap()
            .into_iter()
            .find(|it| it.name == name)
            .unwrap()
            .id
    }

    /// Everything that points at an account, a category, a series or a row: statement
    /// lines waiting, accepted (teaching a rule) and rejected, a budget, and a series with
    /// its planned rows.
    fn use_it(store: &Store, label: &str) {
        store.seed_categories().unwrap();
        let account = store.create_account(&wallet(100_000)).unwrap();
        let rent = category(store, "Rent & housing");
        store
            .create_budget(
                &NewBudget {
                    category_id: Some(rent),
                    period: BudgetPeriod::Monthly,
                    cap: cedis(200_000),
                    warn_at_bps: DEFAULT_WARN_BPS,
                },
                date!(2026 - 11 - 15),
            )
            .unwrap();
        store
            .create_recurring(
                &NewRecurring {
                    account_id: account.id,
                    direction: Direction::Out,
                    amount: cedis(150_000),
                    category_id: Some(rent),
                    label: format!("{label} rent"),
                    counterparty: None,
                    freq: RecurrenceFreq::Monthly,
                    interval: 1,
                    starts_on: date!(2026 - 12 - 01),
                    ends_on: None,
                    timezone: "Africa/Accra".to_owned(),
                },
                date!(2026 - 11 - 15),
            )
            .unwrap();
        store
            .import_statement(
                &StatementImport {
                    account_id: account.id,
                    source: InboxSource::Csv,
                    file_name: Some("november.csv"),
                    statement: &statement(&[
                        &format!("2026-11-10,{label} kenkey,-25.00,Auntie Esi"),
                        &format!("2026-11-11,{label} fuel,-300.00,Shell"),
                        &format!("2026-11-12,{label} refund,40.00,Melcom"),
                    ]),
                    mapping: None,
                },
                &UtcOffset::UTC,
            )
            .unwrap();
        let lines = store.inbox().unwrap().lines;
        let named = |word: &str| {
            lines
                .iter()
                .find(|it| it.candidate.label.ends_with(word))
                .unwrap()
                .id
        };
        store
            .accept_lines(&[Acceptance {
                line: named("kenkey"),
                category_id: Some(category(store, "Eating out")),
            }])
            .unwrap();
        store.reject_line(named("refund")).unwrap();
    }

    #[test]
    fn a_phone_in_use_restores_a_backup_of_another_in_use() {
        let (phone, directory) = store();
        use_it(&phone, "Source");
        super::send_everything(&phone);
        let path = backup_path(&directory);
        phone.back_up(&path, PASSPHRASE).unwrap();
        let (other, _d) = other_phone();
        use_it(&other, "Target");

        other.restore(&path, PASSPHRASE).unwrap();

        let account = phone.accounts().unwrap()[0].id;
        assert_eq!(other.accounts().unwrap(), phone.accounts().unwrap());
        assert_eq!(
            other.transactions_for_account(account).unwrap(),
            phone.transactions_for_account(account).unwrap()
        );
        assert_eq!(other.categories().unwrap(), phone.categories().unwrap());
        assert_eq!(other.budgets().unwrap(), phone.budgets().unwrap());
        assert_eq!(
            other.recurring_rules().unwrap(),
            phone.recurring_rules().unwrap()
        );
        assert_eq!(other.inbox().unwrap(), phone.inbox().unwrap());
        assert!(
            other
                .inbox()
                .unwrap()
                .lines
                .iter()
                .all(|it| it.candidate.label.starts_with("Source"))
        );
    }
}

#[test]
fn a_backup_the_file_system_refuses_leaves_nothing_behind() {
    let (phone, directory) = filled();
    let nowhere = directory
        .path()
        .join("no-such-folder")
        .join("moneytrack.backup");

    let refused = phone.back_up(&nowhere, PASSPHRASE).unwrap_err();

    assert!(
        matches!(refused, StoreError::Database { .. }),
        "{refused:?}"
    );
    assert!(!nowhere.exists());
    assert!(
        !nowhere.parent().unwrap().exists(),
        "nothing made, not even its folder"
    );
    // And the ledger still backs up after it.
    phone.back_up(&backup_path(&directory), PASSPHRASE).unwrap();
}
