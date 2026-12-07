//! Keeping the shared ledger a device belongs to: joining from an invitation, recording the
//! slot it claimed, leaving, and keeping the key out of backups.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::collections::BTreeMap;

use common::{FixedClock, NOW, as_revision, key, ledger_file, other_key, raw_connection, store};
use mt_store::{SharedLedger, Store, StoreError};
use mt_sync::invite::{FolderId, Invitation};
use mt_sync::log::Epoch;
use mt_sync::seal::{KEY_LEN, LedgerKey};
use mt_sync::transport::{Position, SlotId};
use tempfile::TempDir;

const PASSPHRASE: &str = "correct horse battery";

fn slots() -> Vec<SlotId> {
    (1..=4).map(|n| SlotId::new(format!("slot-{n}"))).collect()
}

fn invitation(folder: &str, key_byte: u8) -> Invitation {
    Invitation::new(
        FolderId::new(folder),
        slots(),
        LedgerKey::from_bytes(&[key_byte; KEY_LEN]).unwrap(),
    )
    .unwrap()
}

fn kept(store: &Store) -> SharedLedger {
    store.shared_ledger().unwrap().expect("in a shared ledger")
}

fn assert_kept(shared: &SharedLedger, folder: &str, key_byte: u8) {
    assert_eq!(shared.invitation.folder(), &FolderId::new(folder));
    assert_eq!(shared.invitation.slots(), slots().as_slice());
    assert_eq!(shared.invitation.key().as_bytes(), &[key_byte; KEY_LEN]);
}

fn other_device() -> (Store, TempDir) {
    let directory = TempDir::new().unwrap();
    let store =
        Store::open_with(&ledger_file(&directory), &other_key(), FixedClock::at(NOW)).unwrap();
    (store, directory)
}

#[test]
fn a_device_in_no_shared_ledger_says_so() {
    let (store, _directory) = store();

    assert!(store.shared_ledger().unwrap().is_none());
}

#[test]
fn a_joined_ledger_is_kept_between_launches() {
    let (store, directory) = store();
    store
        .join_shared_ledger(&invitation("folder-a", 7))
        .unwrap();
    drop(store);

    let store = Store::open_with(&ledger_file(&directory), &key(), FixedClock::at(NOW)).unwrap();

    let shared = kept(&store);
    assert_kept(&shared, "folder-a", 7);
    assert_eq!(shared.own_slot, None);
}

#[test]
fn a_device_already_in_a_shared_ledger_cannot_join_another() {
    let (store, _directory) = store();
    store
        .join_shared_ledger(&invitation("folder-a", 7))
        .unwrap();

    let refused = store
        .join_shared_ledger(&invitation("folder-b", 8))
        .unwrap_err();

    assert!(matches!(refused, StoreError::Invalid { .. }), "{refused:?}");
    assert_kept(&kept(&store), "folder-a", 7);
}

#[test]
fn the_claimed_slot_is_recorded_and_must_be_one_of_the_ledgers() {
    let (store, _directory) = store();
    let before = store.set_own_slot(&SlotId::new("slot-2")).unwrap_err();
    assert!(matches!(before, StoreError::Invalid { .. }), "{before:?}");
    store
        .join_shared_ledger(&invitation("folder-a", 7))
        .unwrap();

    let stranger = store.set_own_slot(&SlotId::new("slot-9")).unwrap_err();
    assert!(
        matches!(stranger, StoreError::Invalid { .. }),
        "{stranger:?}"
    );
    assert_eq!(kept(&store).own_slot, None);

    store.set_own_slot(&SlotId::new("slot-2")).unwrap();
    assert_eq!(kept(&store).own_slot, Some(SlotId::new("slot-2")));
    store.set_own_slot(&SlotId::new("slot-3")).unwrap();
    assert_eq!(kept(&store).own_slot, Some(SlotId::new("slot-3")));
}

#[test]
fn leaving_forgets_the_ledger_and_how_far_it_was_read_and_keeps_the_rows() {
    let (store, _directory) = store();
    let account = store.create_account(&common::wallet(0)).unwrap();
    store
        .join_shared_ledger(&invitation("folder-a", 7))
        .unwrap();
    store
        .save_sync_positions(&BTreeMap::from([(
            SlotId::new("slot-1"),
            Position {
                epoch: Epoch::random().unwrap(),
                through: 3,
            },
        )]))
        .unwrap();

    store.leave_shared_ledger().unwrap();

    assert!(store.shared_ledger().unwrap().is_none());
    assert!(store.sync_positions().unwrap().is_empty());
    assert_eq!(store.accounts().unwrap(), vec![account]);
    store.leave_shared_ledger().unwrap();
    store
        .join_shared_ledger(&invitation("folder-b", 8))
        .unwrap();
    assert_kept(&kept(&store), "folder-b", 8);
}

#[test]
fn a_backup_carries_no_shared_ledger_and_a_restore_keeps_the_devices_own() {
    let (phone, directory) = store();
    phone
        .join_shared_ledger(&invitation("folder-a", 7))
        .unwrap();
    phone.set_own_slot(&SlotId::new("slot-1")).unwrap();
    let path = directory.path().join("moneytrack.backup");
    phone.back_up(&path, PASSPHRASE).unwrap();

    let file = rusqlite::Connection::open(&path).unwrap();
    file.pragma_update(None, "key", PASSPHRASE).unwrap();
    let rows: i64 = file
        .query_row("SELECT count(*) FROM shared_ledger", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0, "the key never leaves in a backup");
    drop(file);

    // Restored onto a device in another shared ledger, that device stays in its own.
    let (mac, _mac_directory) = other_device();
    mac.join_shared_ledger(&invitation("folder-b", 8)).unwrap();
    mac.restore(&path, PASSPHRASE).unwrap();
    assert_kept(&kept(&mac), "folder-b", 8);
    // Restored onto a device in none, it is in none until it is invited.
    let (tablet, _tablet_directory) = other_device();
    tablet.restore(&path, PASSPHRASE).unwrap();
    assert!(tablet.shared_ledger().unwrap().is_none());
    // And the phone, restoring its own backup, stays where it was.
    phone.restore(&path, PASSPHRASE).unwrap();
    let shared = kept(&phone);
    assert_kept(&shared, "folder-a", 7);
    assert_eq!(shared.own_slot, Some(SlotId::new("slot-1")));
}

#[test]
fn a_ledger_from_before_shared_ledgers_gains_somewhere_to_keep_one() {
    let (store, directory) = store();
    drop(store);
    as_revision(&raw_connection(&directory), 5);

    let store = Store::open_with(&ledger_file(&directory), &key(), FixedClock::at(NOW)).unwrap();

    assert!(store.shared_ledger().unwrap().is_none());
    store
        .join_shared_ledger(&invitation("folder-a", 7))
        .unwrap();
    assert_kept(&kept(&store), "folder-a", 7);
}

#[test]
fn a_kept_row_the_schema_should_have_refused_is_reported_not_trusted() {
    let (store, directory) = store();
    store
        .join_shared_ledger(&invitation("folder-a", 7))
        .unwrap();
    // Slots the invitation would refuse, written past the store.
    let store = common::change_directly(
        store,
        &directory,
        r#"UPDATE shared_ledger SET slots = '["slot-1","slot-1"]'"#,
    );

    let unreadable = store.shared_ledger().unwrap_err();

    assert!(
        matches!(unreadable, StoreError::UnreadableRow { .. }),
        "{unreadable:?}"
    );
}

#[test]
fn joining_makes_every_row_another_device_wrote_this_devices_to_send() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let own = store.create_account(&common::wallet(0)).unwrap();
    let sent = store.unsent(usize::MAX).unwrap();
    store.mark_sent(&sent).unwrap();
    let starters_before = store.categories().unwrap();
    // A row another device wrote, applied as a sync would.
    let (other, _other_directory) = other_device();
    let theirs = other.create_account(&common::wallet(5)).unwrap();
    store
        .apply_incoming(&other.unsent(usize::MAX).unwrap())
        .unwrap();

    store
        .join_shared_ledger(&invitation("folder-a", 7))
        .unwrap();

    let unsent = store.unsent(usize::MAX).unwrap();
    assert_eq!(unsent.len(), 1, "only the other device's row: {unsent:?}");
    assert_eq!(unsent[0].id(), *theirs.id.as_uuid());
    assert_eq!(unsent[0].sync().device_id, store.device_id());
    assert!(unsent[0].sync().updated_at > theirs.sync.updated_at);
    assert_eq!(
        store.categories().unwrap(),
        starters_before,
        "rows no device wrote are left alone"
    );
    let kept_own = store
        .accounts()
        .unwrap()
        .into_iter()
        .find(|account| account.id == own.id)
        .unwrap();
    assert_eq!(kept_own, own, "this device's own rows are left alone");
}
