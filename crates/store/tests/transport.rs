//! Devices trading rows through a folder of slots, as a shared ledger will on Drive.
//!
//! Each test opens two or three stores and a folder in memory standing in for the shared
//! Drive folder. Every device writes its own slot and reads the others through
//! `mt_sync::transport::Syncer`, so what is tested is the whole exchange — push, pull, the
//! retry after a slot waits on another, the stops, a slot emptied or rolled back, a restore —
//! against the real store.

#![forbid(unsafe_code)]
// Most syncs here only move rows along before the one under test; the reports that matter
// are read.
#![allow(unused_must_use)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::Arc;

use common::{FixedClock, NOW, cedis, change_directly, key, ledger_file, spend, wallet};
use mt_core::enums::{BudgetPeriod, CategoryKind};
use mt_core::ids::{CategoryId, DeviceId};
use mt_store::{Applied, DEFAULT_WARN_BPS, NewBudget, Store, StoreError};
use mt_sync::claim::claim_slot;
use mt_sync::invite::{FolderId, Invitation};
use mt_sync::log::{DeviceLog, Epoch, LOG_FORMAT};
use mt_sync::row::Row;
use mt_sync::seal::{KEY_LEN, LedgerKey};
use mt_sync::transport::{
    Ledger, MAX_SLOT_BYTES, PUSH_BATCH, Position, Refusal, Report, SlotId, Slots, Stall, SyncError,
    Syncer,
};
use tempfile::TempDir;
use time::Duration;
use time::macros::date;

/// The shared folder, in memory. Can be switched offline, or to read-only, to make writes
/// fail.
#[derive(Default)]
struct Folder {
    slots: RefCell<BTreeMap<SlotId, Vec<u8>>>,
    is_offline: Cell<bool>,
    is_read_only: Cell<bool>,
}

impl Slots for Folder {
    type Error = String;

    fn read(&self, slot: &SlotId) -> Result<Option<Vec<u8>>, String> {
        if self.is_offline.get() {
            return Err("the folder is offline".to_owned());
        }
        Ok(self.slots.borrow().get(slot).cloned())
    }

    fn write(&self, slot: &SlotId, bytes: &[u8]) -> Result<(), String> {
        if self.is_offline.get() {
            return Err("the folder is offline".to_owned());
        }
        if self.is_read_only.get() {
            return Err("the folder is read-only".to_owned());
        }
        self.slots.borrow_mut().insert(slot.clone(), bytes.to_vec());
        Ok(())
    }
}

impl Folder {
    fn put(&self, slot: &SlotId, bytes: &[u8]) {
        self.slots.borrow_mut().insert(slot.clone(), bytes.to_vec());
    }

    fn empty(&self, slot: &SlotId) {
        self.slots.borrow_mut().remove(slot);
    }

    fn get(&self, slot: &SlotId) -> Option<Vec<u8>> {
        self.slots.borrow().get(slot).cloned()
    }
}

const SLOTS: [&str; 4] = ["slot-1", "slot-2", "slot-3", "slot-4"];

fn slot(n: usize) -> SlotId {
    SlotId::new(SLOTS[n - 1])
}

fn all_slots() -> impl Iterator<Item = SlotId> {
    SLOTS.into_iter().map(SlotId::new)
}

/// The key every device of the test's shared ledger holds.
fn ledger_key() -> LedgerKey {
    LedgerKey::from_bytes(&[0x5A; KEY_LEN]).unwrap()
}

/// A device's syncer for slot `n` of the shared ledger, reading from the start.
fn syncer(n: usize) -> Syncer {
    Syncer::new(slot(n), all_slots(), ledger_key())
}

/// The log slot `n` holds, opened under the ledger key.
fn log_in(folder: &Folder, n: usize) -> DeviceLog {
    let sealed = folder.get(&slot(n)).unwrap();
    DeviceLog::decode(&ledger_key().open(&slot(n), &sealed).unwrap()).unwrap()
}

/// Puts `log` in slot `n`, sealed under the ledger key as a device would.
fn put_log(folder: &Folder, n: usize, log: &DeviceLog) {
    put_bytes(folder, n, &log.encode().unwrap());
}

/// Puts `bytes` in slot `n`, sealed under the ledger key.
fn put_bytes(folder: &Folder, n: usize, bytes: &[u8]) {
    folder.put(&slot(n), &ledger_key().seal(&slot(n), bytes).unwrap());
}

/// A log for `device`, one entry per batch, written by hand as a device would.
fn log_of(device: DeviceId, entries: Vec<Vec<Row>>) -> DeviceLog {
    let mut log = DeviceLog::new(device, Epoch::random().unwrap());
    for rows in entries {
        log.append(rows);
    }
    log
}

/// `row` as though `device` had written it last.
fn stamped(row: Row, device: DeviceId) -> Row {
    match row {
        Row::Account(mut account) => {
            account.sync.device_id = device;
            Row::Account(account)
        }
        Row::Transaction(mut transaction) => {
            transaction.sync.device_id = device;
            Row::Transaction(transaction)
        }
        other => panic!("not restamped in these tests: {other:?}"),
    }
}

/// What a store has not sent yet: here, an account and then a row on it.
fn account_then_row(store: &Store) -> (Row, Row) {
    let account = store.create_account(&wallet(0)).unwrap();
    store.record_transaction(&spend(account.id, 700)).unwrap();
    let [first, second] = <[Row; 2]>::try_from(store.unsent(usize::MAX).unwrap()).unwrap();
    (first, second)
}

/// One installation with its slot in the shared folder.
struct Device {
    store: Store,
    clock: Arc<FixedClock>,
    syncer: Syncer,
    _directory: TempDir,
}

impl Device {
    fn sync(&mut self, folder: &Folder) -> Report<Applied> {
        self.syncer.sync(&self.store, folder).unwrap()
    }
}

/// A device writing slot `n`, with the starter categories seeded as on first open.
fn device(n: usize) -> Device {
    let clock = FixedClock::at(NOW);
    let directory = TempDir::new().unwrap();
    let store = Store::open_with(&ledger_file(&directory), &key(), clock.clone()).unwrap();
    store.seed_categories().unwrap();
    Device {
        store,
        clock,
        syncer: syncer(n),
        _directory: directory,
    }
}

fn spending(store: &Store) -> Vec<CategoryId> {
    store
        .categories()
        .unwrap()
        .into_iter()
        .filter(|category| category.kind == CategoryKind::Expense)
        .map(|category| category.id)
        .collect()
}

fn weekly_limit(store: &Store, category: CategoryId, today: time::Date) {
    store
        .create_budget(
            &NewBudget {
                category_id: Some(category),
                period: BudgetPeriod::Weekly,
                cap: cedis(50_000),
                warn_at_bps: DEFAULT_WARN_BPS,
            },
            today,
        )
        .unwrap();
}

#[test]
fn rows_made_on_one_device_reach_every_other_through_its_slot() {
    let folder = Folder::default();
    let (mut phone, mut mac, mut partner) = (device(1), device(2), device(3));
    let account = phone.store.create_account(&wallet(10_000)).unwrap();
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();

    let report = phone.sync(&folder);
    assert_eq!(report.pushed, 2);
    assert!(report.applied.is_empty());
    assert!(phone.store.unsent(usize::MAX).unwrap().is_empty());

    for other in [&mut mac, &mut partner] {
        let report = other.sync(&folder);
        assert_eq!(report.pushed, 0);
        assert!(report.stalls.is_empty(), "{:?}", report.stalls);
        assert_eq!(report.applied.len(), 1);
        assert_eq!(report.applied[0].inserted, 2);
        assert_eq!(
            other.store.accounts().unwrap(),
            phone.store.accounts().unwrap()
        );
        assert_eq!(
            other.store.transactions_for_account(account.id).unwrap(),
            phone.store.transactions_for_account(account.id).unwrap()
        );
        // What arrived is not this device's to pass on.
        assert!(other.store.unsent(usize::MAX).unwrap().is_empty());
    }
    // Nothing new anywhere: a second round moves nothing and starts nothing again.
    for each in [&mut phone, &mut mac, &mut partner] {
        let report = each.sync(&folder);
        assert_eq!(report.pushed, 0);
        assert!(!report.restarted);
        assert!(report.applied.is_empty());
    }
    // Each device started its log on its first sync; only the phone's has entries.
    assert_eq!(log_in(&folder, 1).last_seq(), 1);
    assert_eq!(log_in(&folder, 2).last_seq(), 0);
    assert_eq!(log_in(&folder, 3).last_seq(), 0);
}

#[test]
fn edits_on_two_devices_settle_on_the_newer_everywhere() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let row = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&folder);
    mac.sync(&folder);
    let categories = spending(&phone.store);

    phone.clock.advance(Duration::minutes(1));
    phone
        .store
        .set_category(row.id, Some(categories[0]))
        .unwrap();
    mac.clock.advance(Duration::minutes(2));
    let newer = mac.store.set_category(row.id, Some(categories[1])).unwrap();

    // The Mac pushes its newer edit and keeps out the phone's older one; the phone takes
    // the Mac's on its next sync.
    phone.sync(&folder);
    mac.sync(&folder);
    phone.sync(&folder);

    for each in [&phone, &mac] {
        assert_eq!(
            each.store.transactions_for_account(account.id).unwrap(),
            vec![newer.clone()]
        );
        assert!(each.store.unsent(usize::MAX).unwrap().is_empty());
    }
}

#[test]
fn a_slot_waiting_on_a_row_from_a_later_slot_is_applied_in_the_same_sync() {
    let folder = Folder::default();
    // The Mac writes slot 1 and the partner slot 2, so a reader comes to the Mac's first.
    let (mut mac, mut partner, mut phone) = (device(1), device(2), device(3));
    let account = partner.store.create_account(&wallet(0)).unwrap();
    partner.sync(&folder);
    mac.sync(&folder);
    // A row on the partner's account, made on the Mac: the phone reads it before the
    // account has reached it.
    mac.store
        .record_transaction(&spend(account.id, 700))
        .unwrap();
    mac.sync(&folder);

    let report = phone.sync(&folder);

    assert!(report.stalls.is_empty(), "{:?}", report.stalls);
    assert_eq!(report.applied.len(), 2);
    assert_eq!(
        phone.store.transactions_for_account(account.id).unwrap(),
        mac.store.transactions_for_account(account.id).unwrap()
    );
}

#[test]
fn a_row_no_slot_brings_waits_and_names_its_slot() {
    let folder = Folder::default();
    let (partner, mut phone) = (device(3), device(2));
    // The partner's log holds a row on an account it never sent.
    let (_account, row) = account_then_row(&partner.store);
    put_log(
        &folder,
        3,
        &log_of(partner.store.device_id(), vec![vec![row]]),
    );

    let report = phone.sync(&folder);

    assert!(report.applied.is_empty());
    let [
        Stall::Waiting {
            slot: waiting,
            reason,
        },
    ] = report.stalls.as_slice()
    else {
        panic!("expected one waiting slot, got {:?}", report.stalls);
    };
    assert_eq!(*waiting, slot(3));
    assert!(reason.contains("points at an account"), "{reason}");
    // It is tried again from the same place: nothing was skipped.
    assert_eq!(phone.syncer.positions()[&slot(3)].through, 0);
}

#[test]
fn slots_each_waiting_on_the_other_stop_and_both_are_named() {
    let folder = Folder::default();
    let (x, y, mut phone) = (device(3), device(4), device(1));
    let (x_account, x_row) = account_then_row(&x.store);
    let (y_account, y_row) = account_then_row(&y.store);
    let (x_id, y_id) = (x.store.device_id(), y.store.device_id());
    // Each slot's first entry points at an account the other slot brings only later.
    put_log(
        &folder,
        3,
        &log_of(x_id, vec![vec![stamped(y_row, x_id)], vec![x_account]]),
    );
    put_log(
        &folder,
        4,
        &log_of(y_id, vec![vec![stamped(x_row, y_id)], vec![y_account]]),
    );

    let report = phone.sync(&folder);

    assert!(report.applied.is_empty());
    let waiting: Vec<&SlotId> = report
        .stalls
        .iter()
        .map(|stall| match stall {
            Stall::Waiting { slot, .. } => slot,
            other => panic!("expected only waiting slots, got {other:?}"),
        })
        .collect();
    assert_eq!(waiting, [&slot(3), &slot(4)]);
}

#[test]
fn a_row_its_slots_device_did_not_write_is_rejected_unapplied() {
    let folder = Folder::default();
    let (phone, mut mac) = (device(1), device(2));
    let (account, _row) = account_then_row(&phone.store);
    // A log claiming to be device 99's, carrying a row the phone wrote.
    let impostor = DeviceId::from_uuid(uuid::Uuid::from_u128(99));
    put_log(&folder, 3, &log_of(impostor, vec![vec![account]]));

    let report = mac.sync(&folder);

    assert!(report.applied.is_empty());
    assert!(mac.store.accounts().unwrap().is_empty());
    assert!(
        matches!(report.stalls.as_slice(),
            [Stall::Rejected { slot: s, reason }]
                if *s == slot(3) && reason.contains("last written by device")),
        "{:?}",
        report.stalls
    );
}

#[test]
fn a_row_the_schema_refuses_stalls_its_slot_and_the_others_carry_on() {
    let folder = Folder::default();
    let (mut phone, mut partner) = (device(1), device(3));
    let Device {
        store,
        syncer,
        clock,
        _directory,
    } = device(2);
    // This device's schema vetoes any account from elsewhere, as a newer rule might.
    let store = change_directly(
        store,
        &_directory,
        "CREATE TRIGGER no_accounts BEFORE INSERT ON accounts
         BEGIN SELECT RAISE(ABORT, 'no accounts here'); END;",
    );
    let mut mac = Device {
        store,
        syncer,
        clock,
        _directory,
    };
    phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    let food = spending(&partner.store)[0];
    weekly_limit(&partner.store, food, date!(2026 - 12 - 01));
    partner.sync(&folder);

    let report = mac.sync(&folder);

    assert!(
        matches!(report.stalls.as_slice(),
            [Stall::Rejected { slot: s, reason }]
                if *s == slot(1) && reason.contains("trigger rule of the schema")),
        "{:?}",
        report.stalls
    );
    assert_eq!(report.applied.len(), 1, "the partner's slot still applies");
    assert_eq!(mac.store.budgets().unwrap().len(), 1);
}

/// A store whose `nth` apply fails as a broken ledger would.
struct FailingApply<'a> {
    store: &'a Store,
    calls: Cell<usize>,
    nth: usize,
}

impl Ledger for FailingApply<'_> {
    type Applied = Applied;
    type Error = String;

    fn device_id(&self) -> DeviceId {
        self.store.device_id()
    }

    fn unsent(&self, most: usize) -> Result<Vec<Row>, String> {
        self.store.unsent(most).map_err(|error| error.to_string())
    }

    fn mark_sent(&self, rows: &[Row]) -> Result<usize, String> {
        self.store
            .mark_sent(rows)
            .map_err(|error| error.to_string())
    }

    fn resend_own(&self) -> Result<usize, String> {
        self.store.resend_own().map_err(|error| error.to_string())
    }

    fn apply_incoming(&self, rows: &[Row]) -> Result<Applied, Refusal<String>> {
        self.calls.set(self.calls.get() + 1);
        if self.calls.get() == self.nth {
            return Err(Refusal::Failed("the disk is full".to_owned()));
        }
        <Store as Ledger>::apply_incoming(self.store, rows)
            .map_err(|refusal| refusal.map(|error| error.to_string()))
    }
}

#[test]
fn a_ledger_that_fails_stops_the_sync_where_it_got_to() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&folder);
    let failing = FailingApply {
        store: &mac.store,
        calls: Cell::new(0),
        nth: 2,
    };

    let failed = mac.syncer.sync(&failing, &folder).unwrap_err();

    assert_eq!(
        failed,
        SyncError::Ledger {
            operation: "applying another device's rows",
            reason: "the disk is full".to_owned()
        }
    );
    assert_eq!(mac.syncer.positions()[&slot(1)].through, 1);
    // The next sync picks up at the entry that failed.
    let report = mac.sync(&folder);
    assert_eq!(report.applied.len(), 1);
    assert_eq!(report.applied[0].inserted, 1);
}

#[test]
fn a_conflict_stops_that_slot_and_the_others_carry_on() {
    let folder = Folder::default();
    let (mut phone, mut mac, mut partner) = (device(1), device(2), device(3));
    let food = spending(&phone.store)[0];
    // Two limits on the same spending over overlapping dates, set on two devices.
    weekly_limit(&phone.store, food, date!(2026 - 12 - 01));
    weekly_limit(&mac.store, food, date!(2026 - 12 - 03));
    let account = partner.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    partner.sync(&folder);

    let report = mac.sync(&folder);

    let conflicts: Vec<&Stall> = report
        .stalls
        .iter()
        .filter(|stall| matches!(stall, Stall::Conflict { .. }))
        .collect();
    let [Stall::Conflict { slot: stopped, .. }] = conflicts.as_slice() else {
        panic!("expected one conflict, got {:?}", report.stalls);
    };
    assert_eq!(*stopped, slot(1));
    // The partner's slot was applied all the same.
    assert_eq!(mac.store.accounts().unwrap()[0].id, account.id);
    // The Mac's own limit still went out, and the phone stops on it in turn.
    assert_eq!(report.pushed, 1);
    let report = phone.sync(&folder);
    assert!(
        matches!(
            report.stalls.as_slice(),
            [Stall::Conflict { slot: stopped, .. }] if *stopped == slot(2)
        ),
        "{:?}",
        report.stalls
    );
    // Next time the Mac stops at the same entry: nothing past it was skipped.
    let again = mac.sync(&folder);
    assert!(again.applied.is_empty());
    assert!(matches!(again.stalls.as_slice(), [Stall::Conflict { .. }]));
}

#[test]
fn rows_whose_slot_could_not_be_written_stay_unsent_and_go_next_time() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    phone.store.create_account(&wallet(0)).unwrap();

    folder.is_offline.set(true);
    let failed = phone.syncer.sync(&phone.store, &folder).unwrap_err();
    assert!(matches!(failed, SyncError::Read { .. }), "{failed:?}");
    assert_eq!(phone.store.unsent(usize::MAX).unwrap().len(), 1);

    folder.is_offline.set(false);
    assert_eq!(phone.sync(&folder).pushed, 1);
    mac.sync(&folder);
    assert_eq!(
        mac.store.accounts().unwrap(),
        phone.store.accounts().unwrap()
    );
}

/// A folder that reads but refuses every write, as Drive does when access is withdrawn.
struct ReadOnly<'a>(&'a Folder);

impl Slots for ReadOnly<'_> {
    type Error = String;

    fn read(&self, slot: &SlotId) -> Result<Option<Vec<u8>>, String> {
        self.0.read(slot)
    }

    fn write(&self, _slot: &SlotId, _bytes: &[u8]) -> Result<(), String> {
        Err("access to the slot was withdrawn".to_owned())
    }
}

#[test]
fn a_refused_write_marks_nothing_sent() {
    let folder = Folder::default();
    let mut phone = device(1);
    phone.store.create_account(&wallet(0)).unwrap();

    let failed = phone
        .syncer
        .sync(&phone.store, &ReadOnly(&folder))
        .unwrap_err();

    assert_eq!(
        failed,
        SyncError::Write {
            slot: slot(1),
            reason: "access to the slot was withdrawn".to_owned()
        }
    );
    assert_eq!(phone.store.unsent(usize::MAX).unwrap().len(), 1);
    assert!(folder.get(&slot(1)).is_none());
}

#[test]
fn more_rows_than_one_entry_holds_go_out_as_several_entries_in_one_sync() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    let account = phone.store.create_account(&wallet(0)).unwrap();
    for n in 0..PUSH_BATCH {
        let minor = i64::try_from(n).unwrap() + 1;
        phone
            .store
            .record_transaction(&spend(account.id, minor))
            .unwrap();
    }

    let report = phone.sync(&folder);

    assert_eq!(report.pushed, PUSH_BATCH + 1);
    assert_eq!(log_in(&folder, 1).last_seq(), 2);
    let report = mac.sync(&folder);
    assert_eq!(report.applied.len(), 2);
    assert_eq!(
        mac.store
            .transactions_for_account(account.id)
            .unwrap()
            .len(),
        PUSH_BATCH
    );
}

#[test]
fn a_device_that_forgets_how_far_it_read_ends_where_it_was() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&folder);
    mac.sync(&folder);
    let before = mac.store.transactions_for_account(account.id).unwrap();

    mac.syncer = syncer(2);
    let report = mac.sync(&folder);

    assert_eq!(report.applied.len(), 1);
    assert_eq!(report.applied[0].same, 2);
    assert_eq!(
        mac.store.transactions_for_account(account.id).unwrap(),
        before
    );
    assert!(mac.store.unsent(usize::MAX).unwrap().is_empty());
}

#[test]
fn a_device_resuming_from_its_positions_applies_only_what_is_new() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    mac.sync(&folder);
    let kept = mac.syncer.positions().clone();
    assert_eq!(kept[&slot(1)].through, 1);

    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&folder);
    mac.syncer = Syncer::resume(slot(2), all_slots(), kept, ledger_key());
    let report = mac.sync(&folder);

    assert_eq!(report.applied.len(), 1);
    assert_eq!(report.applied[0].inserted, 1);
    assert_eq!(mac.syncer.positions()[&slot(1)].through, 2);
}

#[test]
fn a_slot_holding_another_devices_log_is_never_written() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    let phones_log = folder.get(&slot(1)).unwrap();
    // The Mac is pointed at the phone's slot.
    mac.syncer = syncer(1);
    mac.store.create_account(&wallet(0)).unwrap();

    let failed = mac
        .syncer
        .sync(&mac.store, &folder)
        .unwrap()
        .blocked
        .unwrap();

    assert_eq!(
        failed,
        SyncError::SlotTaken {
            slot: slot(1),
            owner: phone.store.device_id()
        }
    );
    assert_eq!(folder.get(&slot(1)).unwrap(), phones_log);
    assert_eq!(mac.store.unsent(usize::MAX).unwrap().len(), 1);
}

#[test]
fn slots_that_cannot_be_read_are_named_and_the_rest_apply() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    folder.put(&slot(3), b"not a log");
    let newer = format!(r#"{{"format": {}, "device_id": "x"}}"#, LOG_FORMAT + 1);
    put_bytes(&folder, 4, newer.as_bytes());

    let report = mac.sync(&folder);

    assert_eq!(report.applied.len(), 1);
    assert_eq!(report.stalls.len(), 2, "{:?}", report.stalls);
    assert!(matches!(&report.stalls[0], Stall::Unreadable { slot: s, .. } if *s == slot(3)));
    assert_eq!(
        report.stalls[1],
        Stall::TooNew {
            slot: slot(4),
            format: LOG_FORMAT + 1
        }
    );
}

#[test]
fn a_log_under_this_devices_id_in_another_slot_is_a_clash_not_applied() {
    let folder = Folder::default();
    let mut mac = device(2);
    put_log(&folder, 3, &log_of(mac.store.device_id(), vec![Vec::new()]));

    let report = mac.sync(&folder);

    assert_eq!(report.stalls, vec![Stall::Clash { slot: slot(3) }]);
    assert!(report.applied.is_empty());
}

#[test]
fn the_folder_holds_only_ciphertext() {
    let folder = Folder::default();
    let mut phone = device(1);
    let mut named = wallet(0);
    named.name = "Ama's savings".to_owned();
    phone.store.create_account(&named).unwrap();

    phone.sync(&folder);

    let sealed = folder.get(&slot(1)).unwrap();
    assert!(!String::from_utf8_lossy(&sealed).contains("savings"));
    assert_eq!(&sealed[..4], b"MTSL");
}

#[test]
fn a_slot_under_another_key_or_moved_from_another_slot_is_named_forged() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    // Slot 3 holds the phone's log copied over from slot 1; slot 4 a log sealed under
    // another ledger's key.
    folder.put(&slot(3), &folder.get(&slot(1)).unwrap());
    let stranger = LedgerKey::generate().unwrap();
    let foreign = log_of(DeviceId::from_uuid(uuid::Uuid::from_u128(99)), Vec::new());
    folder.put(
        &slot(4),
        &stranger.seal(&slot(4), &foreign.encode().unwrap()).unwrap(),
    );

    let report = mac.sync(&folder);

    assert_eq!(
        report.applied.len(),
        1,
        "the phone's own slot still applies"
    );
    assert_eq!(
        report.stalls,
        vec![
            Stall::Forged { slot: slot(3) },
            Stall::Forged { slot: slot(4) }
        ]
    );
}

#[test]
fn a_device_holding_the_wrong_key_writes_nothing_over_its_slot() {
    let folder = Folder::default();
    let mut phone = device(1);
    phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    let before = folder.get(&slot(1)).unwrap();
    phone.syncer = Syncer::new(slot(1), all_slots(), LedgerKey::generate().unwrap());
    phone.store.create_account(&wallet(0)).unwrap();

    let failed = phone
        .syncer
        .sync(&phone.store, &folder)
        .unwrap()
        .blocked
        .unwrap();

    assert!(matches!(failed, SyncError::OwnSeal { .. }), "{failed:?}");
    assert_eq!(folder.get(&slot(1)).unwrap(), before);
    assert_eq!(phone.store.unsent(usize::MAX).unwrap().len(), 1);
}

#[test]
fn positions_are_kept_between_launches_and_a_resumed_sync_applies_only_what_is_new() {
    let folder = Folder::default();
    let mut phone = device(1);
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    let directory = TempDir::new().unwrap();
    let path = ledger_file(&directory);
    {
        let mac = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap();
        let mut syncer = syncer(2);
        syncer.sync(&mac, &folder).unwrap();
        mac.save_sync_positions(syncer.positions()).unwrap();
    }
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&folder);

    let mac = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap();
    let kept = mac.sync_positions().unwrap();
    let through: Vec<(&SlotId, u64)> = kept.iter().map(|(s, p)| (s, p.through)).collect();
    assert_eq!(through, [(&slot(1), 1), (&slot(2), 0)]);
    assert_eq!(kept[&slot(1)].epoch, log_in(&folder, 1).epoch());
    let mut syncer = Syncer::resume(slot(2), all_slots(), kept, ledger_key());
    let report = syncer.sync(&mac, &folder).unwrap();

    assert_eq!(report.applied.len(), 1);
    assert_eq!(report.applied[0].inserted, 1);
    assert_eq!(mac.transactions_for_account(account.id).unwrap().len(), 1);
}

#[test]
fn saving_positions_replaces_them_all_or_none() {
    let phone = device(1);
    let epoch = Epoch::random().unwrap();
    let at = |through| Position { epoch, through };
    assert!(phone.store.sync_positions().unwrap().is_empty());
    phone
        .store
        .save_sync_positions(&BTreeMap::from([(slot(2), at(4)), (slot(3), at(0))]))
        .unwrap();

    phone
        .store
        .save_sync_positions(&BTreeMap::from([(slot(2), at(7))]))
        .unwrap();
    assert_eq!(
        phone.store.sync_positions().unwrap(),
        BTreeMap::from([(slot(2), at(7))])
    );

    for refused in [
        BTreeMap::from([(slot(2), at(8)), (SlotId::new(""), at(1))]),
        BTreeMap::from([(slot(2), at(8)), (SlotId::new("x".repeat(257)), at(1))]),
        BTreeMap::from([(slot(2), at(8)), (slot(3), at(u64::MAX))]),
    ] {
        let error = phone.store.save_sync_positions(&refused).unwrap_err();
        assert!(matches!(error, StoreError::Invalid { .. }), "{error:?}");
        assert_eq!(
            phone.store.sync_positions().unwrap(),
            BTreeMap::from([(slot(2), at(7))]),
            "nothing was written"
        );
    }
    let longest = BTreeMap::from([(
        SlotId::new("é".repeat(128)),
        at(u64::try_from(i64::MAX).unwrap()),
    )]);
    phone.store.save_sync_positions(&longest).unwrap();
    assert_eq!(phone.store.sync_positions().unwrap(), longest);
}

#[test]
fn an_emptied_slot_is_started_again_with_everything_its_device_wrote() {
    let folder = Folder::default();
    let (mut phone, mut mac, mut partner) = (device(1), device(2), device(3));
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&folder);
    mac.sync(&folder);

    folder.empty(&slot(1));
    phone
        .store
        .record_transaction(&spend(account.id, 900))
        .unwrap();
    let report = phone.sync(&folder);

    assert!(report.restarted);
    assert_eq!(report.pushed, 3);
    assert!(phone.store.unsent(usize::MAX).unwrap().is_empty());
    // A device that never read the old log gets everything from the new one.
    partner.sync(&folder);
    assert_eq!(
        partner.store.transactions_for_account(account.id).unwrap(),
        phone.store.transactions_for_account(account.id).unwrap()
    );
    // One that had read the old log reads the new one from the top, and only the new row
    // is new to it.
    let report = mac.sync(&folder);
    assert!(report.stalls.is_empty(), "{:?}", report.stalls);
    assert_eq!(report.applied.len(), 1);
    assert_eq!((report.applied[0].same, report.applied[0].inserted), (2, 1));
}

#[test]
fn a_slot_put_back_to_an_older_copy_stops_its_readers_until_its_device_starts_again() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    let older = folder.get(&slot(1)).unwrap();
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&folder);
    mac.sync(&folder);

    folder.put(&slot(1), &older);
    let report = mac.sync(&folder);
    assert_eq!(
        report.stalls,
        vec![Stall::Rewound {
            slot: slot(1),
            had: 2,
            found: 1
        }]
    );

    let report = phone.sync(&folder);
    assert!(report.restarted);
    assert_eq!(report.pushed, 2);
    let report = mac.sync(&folder);
    assert!(report.stalls.is_empty(), "{:?}", report.stalls);
    assert_eq!(report.applied.len(), 1);
    assert_eq!(report.applied[0].same, 2);
}

#[test]
fn a_restored_device_gets_back_what_it_sent_after_the_backup() {
    let folder = Folder::default();
    let mut phone = device(1);
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    let backup = phone._directory.path().join("moneytrack.backup");
    phone
        .store
        .back_up(&backup, "correct horse battery")
        .unwrap();
    let after = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&folder);

    phone
        .store
        .restore(&backup, "correct horse battery")
        .unwrap();
    assert!(
        phone
            .store
            .transactions_for_account(account.id)
            .unwrap()
            .is_empty()
    );
    // The app starts again from the positions the restore left: none.
    phone.syncer = Syncer::resume(
        slot(1),
        all_slots(),
        phone.store.sync_positions().unwrap(),
        ledger_key(),
    );
    let report = phone.sync(&folder);

    assert!(
        report.restarted,
        "with no position kept for its own slot, it cannot tell what the slot is missing"
    );
    assert_eq!(
        phone.store.transactions_for_account(account.id).unwrap(),
        vec![after]
    );
    assert!(phone.store.unsent(usize::MAX).unwrap().is_empty());
}

#[test]
fn a_device_whose_slot_was_taken_claims_another_and_sends_everything_there() {
    let folder = Folder::default();
    let (mut mac, phone, mut partner) = (device(1), device(2), device(3));
    let account = mac.store.create_account(&wallet(0)).unwrap();
    mac.sync(&folder);
    // The phone's claim lands on slot 1, over the Mac's log.
    put_log(&folder, 1, &log_of(phone.store.device_id(), Vec::new()));
    mac.store
        .record_transaction(&spend(account.id, 500))
        .unwrap();

    let failed = mac
        .syncer
        .sync(&mac.store, &folder)
        .unwrap()
        .blocked
        .unwrap();
    assert!(matches!(failed, SyncError::SlotTaken { .. }), "{failed:?}");
    let every: Vec<SlotId> = all_slots().collect();
    let claimed = claim_slot(&folder, &ledger_key(), mac.store.device_id(), &every, || {}).unwrap();
    assert_eq!(claimed, slot(2));
    mac.syncer.move_to(claimed);
    let report = mac.sync(&folder);

    assert!(report.restarted);
    assert_eq!(report.pushed, 2);
    assert_eq!(mac.syncer.own_slot(), &slot(2));
    partner.sync(&folder);
    assert_eq!(
        partner.store.transactions_for_account(account.id).unwrap(),
        mac.store.transactions_for_account(account.id).unwrap()
    );
}

#[test]
fn a_slot_too_large_to_read_is_named_and_left_unread() {
    let folder = Folder::default();
    let mut mac = device(2);
    folder.put(&slot(3), &vec![0; MAX_SLOT_BYTES + 1]);

    let report = mac.sync(&folder);

    assert_eq!(
        report.stalls,
        vec![Stall::TooLarge {
            slot: slot(3),
            bytes: MAX_SLOT_BYTES + 1
        }]
    );
}

#[test]
fn a_ledger_from_before_shared_ledgers_gains_somewhere_to_keep_positions() {
    let directory = TempDir::new().unwrap();
    let path = ledger_file(&directory);
    drop(Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap());
    common::as_revision(&common::raw_connection(&directory), 4);

    let store = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap();

    assert!(store.sync_positions().unwrap().is_empty());
    let kept = BTreeMap::from([(
        slot(2),
        Position {
            epoch: Epoch::random().unwrap(),
            through: 3,
        },
    )]);
    store.save_sync_positions(&kept).unwrap();
    assert_eq!(store.sync_positions().unwrap(), kept);
}

#[test]
fn a_rolled_back_slot_is_started_again_even_after_a_failed_push_and_a_relaunch() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    let older = folder.get(&slot(1)).unwrap();
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&folder);
    mac.sync(&folder);
    folder.put(&slot(1), &older);

    // The phone reads its rolled-back slot, cannot write, and keeps its positions.
    folder.is_read_only.set(true);
    let failed = phone.syncer.sync(&phone.store, &folder).unwrap_err();
    assert!(matches!(failed, SyncError::Write { .. }), "{failed:?}");
    phone
        .store
        .save_sync_positions(phone.syncer.positions())
        .unwrap();
    folder.is_read_only.set(false);
    // Relaunched, it carries on from what it saved.
    phone.syncer = Syncer::resume(
        slot(1),
        all_slots(),
        phone.store.sync_positions().unwrap(),
        ledger_key(),
    );
    let late = phone
        .store
        .record_transaction(&spend(account.id, 900))
        .unwrap();
    let report = phone.sync(&folder);

    assert!(report.restarted);
    let report = mac.sync(&folder);
    assert!(report.stalls.is_empty(), "{:?}", report.stalls);
    assert!(
        mac.store
            .transactions_for_account(account.id)
            .unwrap()
            .contains(&late)
    );
}

#[test]
fn a_restore_while_the_slot_is_rolled_back_starts_the_slot_again() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    let older = folder.get(&slot(1)).unwrap();
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&folder);
    mac.sync(&folder);
    let backup = phone._directory.path().join("moneytrack.backup");
    phone
        .store
        .back_up(&backup, "correct horse battery")
        .unwrap();
    folder.put(&slot(1), &older);

    phone
        .store
        .restore(&backup, "correct horse battery")
        .unwrap();
    phone.syncer = Syncer::resume(
        slot(1),
        all_slots(),
        phone.store.sync_positions().unwrap(),
        ledger_key(),
    );
    let report = phone.sync(&folder);
    assert!(report.restarted);
    let late = phone
        .store
        .record_transaction(&spend(account.id, 900))
        .unwrap();
    phone.sync(&folder);

    let report = mac.sync(&folder);
    assert!(report.stalls.is_empty(), "{:?}", report.stalls);
    assert!(
        mac.store
            .transactions_for_account(account.id)
            .unwrap()
            .contains(&late)
    );
}

#[test]
fn the_first_sync_into_a_newly_claimed_slot_sends_everything_again() {
    let first_ledger = Folder::default();
    let mut phone = device(1);
    phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&first_ledger);
    assert!(phone.store.unsent(usize::MAX).unwrap().is_empty());

    let second_ledger = Folder::default();
    let every: Vec<SlotId> = all_slots().collect();
    let claimed = claim_slot(
        &second_ledger,
        &ledger_key(),
        phone.store.device_id(),
        &every,
        || {},
    )
    .unwrap();
    phone.syncer = Syncer::new(claimed, all_slots(), ledger_key());
    let report = phone.sync(&second_ledger);

    assert!(report.restarted);
    assert_eq!(report.pushed, 1);
}

#[test]
fn a_device_whose_own_slot_is_damaged_still_receives_and_writes_nothing() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    mac.store.create_account(&wallet(0)).unwrap();
    mac.sync(&folder);
    folder.put(&slot(2), b"a truncated upload");
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);

    let failed = mac
        .syncer
        .sync(&mac.store, &folder)
        .unwrap()
        .blocked
        .unwrap();

    assert!(matches!(failed, SyncError::OwnSeal { .. }), "{failed:?}");
    assert!(
        mac.store
            .accounts()
            .unwrap()
            .iter()
            .any(|held| held.id == account.id)
    );
    assert_eq!(mac.syncer.positions()[&slot(1)].through, 1);
    assert_eq!(folder.get(&slot(2)).unwrap(), b"a truncated upload");
}

#[test]
fn a_phone_restored_from_another_phones_backup_sends_its_unsent_rows_to_everyone() {
    let folder = Folder::default();
    let (old_phone, mut new_phone, mut mac) = (device(1), device(2), device(3));
    let account = old_phone.store.create_account(&wallet(0)).unwrap();
    let backup = old_phone._directory.path().join("moneytrack.backup");
    old_phone
        .store
        .back_up(&backup, "correct horse battery")
        .unwrap();

    new_phone
        .store
        .restore(&backup, "correct horse battery")
        .unwrap();
    new_phone.sync(&folder);
    let later = new_phone.store.create_account(&wallet(0)).unwrap();
    new_phone.sync(&folder);
    let report = mac.sync(&folder);

    assert!(report.stalls.is_empty(), "{:?}", report.stalls);
    let held: Vec<_> = mac
        .store
        .accounts()
        .unwrap()
        .into_iter()
        .map(|held| held.id)
        .collect();
    assert!(held.contains(&account.id) && held.contains(&later.id));
}

#[test]
fn a_delete_made_elsewhere_after_a_backup_survives_restoring_it() {
    let folder = Folder::default();
    let (mut old_phone, mut mac, mut new_phone) = (device(1), device(2), device(3));
    let account = old_phone.store.create_account(&wallet(0)).unwrap();
    old_phone.sync(&folder);
    let spent = old_phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    let backup = old_phone._directory.path().join("moneytrack.backup");
    old_phone
        .store
        .back_up(&backup, "correct horse battery")
        .unwrap();
    old_phone.sync(&folder);
    mac.sync(&folder);
    mac.clock.advance(Duration::hours(1));
    mac.store.delete_transaction(spent.id).unwrap();
    mac.sync(&folder);

    new_phone.clock.advance(Duration::hours(2));
    new_phone
        .store
        .restore(&backup, "correct horse battery")
        .unwrap();
    new_phone.sync(&folder);
    mac.sync(&folder);
    old_phone.sync(&folder);

    for device in [&old_phone, &mac, &new_phone] {
        assert!(
            device
                .store
                .transactions_for_account(account.id)
                .unwrap()
                .is_empty(),
            "the later delete stands on every device"
        );
    }
}

#[test]
fn entries_a_restarted_slot_could_not_apply_are_carried_and_applied_once_they_can_be() {
    let folder = Folder::default();
    let (mut phone, mut mac, mut partner) = (device(1), device(2), device(3));
    let backup = phone._directory.path().join("moneytrack.backup");
    phone
        .store
        .back_up(&backup, "correct horse battery")
        .unwrap();
    let account = mac.store.create_account(&wallet(0)).unwrap();
    mac.sync(&folder);
    phone.sync(&folder);
    partner.sync(&folder);
    let spent = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&folder);
    let macs_log = folder.get(&slot(2)).unwrap();
    folder.put(&slot(2), b"a truncated upload");

    // Restored, the phone lacks the Mac's account, and the Mac's slot will not read: its own
    // transaction waits. Its slot starts again all the same, the transaction carried.
    phone
        .store
        .restore(&backup, "correct horse battery")
        .unwrap();
    phone.syncer = Syncer::resume(
        slot(1),
        all_slots(),
        phone.store.sync_positions().unwrap(),
        ledger_key(),
    );
    let report = phone.sync(&folder);
    assert!(report.restarted);
    assert_eq!(report.blocked, None);
    assert!(
        report.stalls.iter().any(
            |stall| matches!(stall, Stall::Waiting { slot, .. } if *slot == SlotId::new("slot-1"))
        ),
        "{:?}",
        report.stalls
    );
    partner.sync(&folder);
    assert!(
        partner
            .store
            .transactions_for_account(account.id)
            .unwrap()
            .contains(&spent),
        "the carried transaction still reaches the others"
    );

    // Relaunched, and the Mac's slot back: the carried transaction applies here too.
    phone
        .store
        .save_sync_positions(phone.syncer.positions())
        .unwrap();
    phone.syncer = Syncer::resume(
        slot(1),
        all_slots(),
        phone.store.sync_positions().unwrap(),
        ledger_key(),
    );
    folder.put(&slot(2), &macs_log);
    let report = phone.sync(&folder);

    assert!(!report.restarted);
    assert!(report.stalls.is_empty(), "{:?}", report.stalls);
    assert_eq!(
        phone.store.transactions_for_account(account.id).unwrap(),
        vec![spent]
    );
}

/// A device's syncer built only from what its store keeps: the shared ledger it joined, the
/// slot it claimed, and how far it read.
fn syncer_from_store(store: &Store) -> Syncer {
    let shared = store.shared_ledger().unwrap().unwrap();
    let key = LedgerKey::from_bytes(shared.invitation.key().as_bytes()).unwrap();
    Syncer::resume(
        shared.own_slot.unwrap(),
        shared.invitation.slots().iter().cloned(),
        store.sync_positions().unwrap(),
        key,
    )
}

/// Claims a free slot for `store`'s device and records it.
fn claim_and_record(store: &Store, folder: &Folder) {
    let shared = store.shared_ledger().unwrap().unwrap();
    let claimed = claim_slot(
        folder,
        shared.invitation.key(),
        store.device_id(),
        shared.invitation.slots(),
        || {},
    )
    .unwrap();
    store.set_own_slot(&claimed).unwrap();
}

#[test]
fn devices_joined_by_invitation_share_rows_from_what_their_stores_keep() {
    let folder = Folder::default();
    let (mut phone, mut mac, mut partner) = (device(1), device(2), device(3));
    let founding = Invitation::new(
        FolderId::new("folder"),
        all_slots().collect(),
        LedgerKey::generate().unwrap(),
    )
    .unwrap();
    phone.store.join_shared_ledger(&founding).unwrap();
    // The Mac scans the phone's QR code; the partner opens a copy sealed under the words the
    // phone made up, typed the way a phone keyboard might.
    let code = founding.to_code().unwrap();
    mac.store
        .join_shared_ledger(&Invitation::from_code(&code).unwrap())
        .unwrap();
    let sealed = founding.seal().unwrap();
    let typed = format!("{} ", sealed.passphrase.as_str().to_uppercase());
    partner
        .store
        .join_shared_ledger(&Invitation::open(&sealed.bytes, &typed).unwrap())
        .unwrap();
    for device in [&mut phone, &mut mac, &mut partner] {
        claim_and_record(&device.store, &folder);
        device.syncer = syncer_from_store(&device.store);
    }
    let own: std::collections::BTreeSet<SlotId> = [&phone, &mac, &partner]
        .iter()
        .map(|device| device.syncer.own_slot().clone())
        .collect();
    assert_eq!(own.len(), 3, "each device claimed its own slot");

    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone.sync(&folder);
    let mac_report = mac.sync(&folder);
    let partner_report = partner.sync(&folder);

    assert!(mac_report.stalls.is_empty(), "{:?}", mac_report.stalls);
    assert!(
        partner_report.stalls.is_empty(),
        "{:?}",
        partner_report.stalls
    );
    for device in [&mac, &partner] {
        assert!(
            device
                .store
                .accounts()
                .unwrap()
                .iter()
                .any(|held| held.id == account.id)
        );
    }
}

#[test]
fn a_conflict_in_its_own_old_log_does_not_stop_a_restored_device_sending() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    let backup = phone._directory.path().join("moneytrack.backup");
    phone
        .store
        .back_up(&backup, "correct horse battery")
        .unwrap();
    let food = spending(&phone.store)[0];
    weekly_limit(&phone.store, food, date!(2026 - 12 - 01));
    let phones_limit = phone.store.budgets().unwrap()[0].id;
    weekly_limit(&mac.store, food, date!(2026 - 12 - 01));
    phone.sync(&folder);
    mac.sync(&folder);

    phone
        .store
        .restore(&backup, "correct horse battery")
        .unwrap();
    phone.syncer = Syncer::resume(
        slot(1),
        all_slots(),
        phone.store.sync_positions().unwrap(),
        ledger_key(),
    );
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let report = phone.sync(&folder);

    assert!(report.restarted);
    assert_eq!(report.blocked, None);
    assert!(
        matches!(report.stalls.as_slice(), [Stall::Conflict { slot: s, .. }] if *s == slot(1)),
        "{:?}",
        report.stalls
    );
    assert!(phone.store.unsent(usize::MAX).unwrap().is_empty());
    let sent: Vec<uuid::Uuid> = log_in(&folder, 1)
        .entries_after(0)
        .flat_map(|entry| entry.rows.iter().map(Row::id))
        .collect();
    assert!(
        sent.contains(account.id.as_uuid()),
        "the new account went out"
    );
    assert!(
        sent.contains(phones_limit.as_uuid()),
        "the phone's refused limit was carried, not dropped"
    );
}

#[test]
fn a_row_its_own_old_log_holds_that_this_build_rejects_is_carried_not_a_dead_end() {
    let folder = Folder::default();
    let (mut mac, phone) = (device(2), device(1));
    let backup = phone._directory.path().join("moneytrack.backup");
    phone
        .store
        .back_up(&backup, "correct horse battery")
        .unwrap();
    let Device {
        store,
        mut syncer,
        clock,
        _directory,
    } = phone;
    let account = store.create_account(&wallet(0)).unwrap();
    syncer.sync(&store, &folder).unwrap();
    store.restore(&backup, "correct horse battery").unwrap();
    // A later build refuses accounts it once took, as a tightened rule might.
    let store = change_directly(
        store,
        &_directory,
        "CREATE TRIGGER no_accounts BEFORE INSERT ON accounts
         BEGIN SELECT RAISE(ABORT, 'no accounts here'); END;",
    );
    let mut phone = Device {
        syncer: Syncer::resume(
            slot(1),
            all_slots(),
            store.sync_positions().unwrap(),
            ledger_key(),
        ),
        store,
        clock,
        _directory,
    };
    let food = spending(&phone.store)[0];
    weekly_limit(&phone.store, food, date!(2026 - 12 - 01));

    let report = phone.sync(&folder);

    assert!(report.restarted);
    assert!(
        matches!(report.stalls.as_slice(), [Stall::Rejected { slot: s, .. }] if *s == slot(1)),
        "{:?}",
        report.stalls
    );
    mac.sync(&folder);
    assert!(
        mac.store
            .accounts()
            .unwrap()
            .iter()
            .any(|held| held.id == account.id)
    );
    assert_eq!(mac.store.budgets().unwrap().len(), 1);
}

#[test]
fn a_restored_device_keeps_its_own_entries_written_after_one_refused() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    let backup = phone._directory.path().join("moneytrack.backup");
    phone
        .store
        .back_up(&backup, "correct horse battery")
        .unwrap();
    let food = spending(&phone.store)[0];
    weekly_limit(&phone.store, food, date!(2026 - 12 - 01));
    phone.sync(&folder);
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let spent = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&folder);
    weekly_limit(&mac.store, food, date!(2026 - 12 - 01));
    mac.sync(&folder);

    phone
        .store
        .restore(&backup, "correct horse battery")
        .unwrap();
    phone.syncer = Syncer::resume(
        slot(1),
        all_slots(),
        phone.store.sync_positions().unwrap(),
        ledger_key(),
    );
    let report = phone.sync(&folder);

    assert!(report.restarted);
    assert!(
        matches!(report.stalls.as_slice(), [Stall::Conflict { slot: s, .. }] if *s == slot(1)),
        "{:?}",
        report.stalls
    );
    assert!(phone.store.accounts().unwrap().contains(&account));
    assert_eq!(
        phone.store.transactions_for_account(account.id).unwrap(),
        vec![spent]
    );
    let again = phone.sync(&folder);
    assert!(
        phone.store.accounts().unwrap().contains(&account),
        "{again:?}"
    );
}

#[test]
fn a_device_that_moves_to_another_shared_ledger_takes_everything_it_holds() {
    let first = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    let account = mac.store.create_account(&wallet(0)).unwrap();
    mac.sync(&first);
    phone.sync(&first);
    let spent = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&first);

    let second = Folder::default();
    phone.store.leave_shared_ledger().unwrap();
    phone
        .store
        .join_shared_ledger(
            &Invitation::new(FolderId::new("second"), all_slots().collect(), ledger_key()).unwrap(),
        )
        .unwrap();
    phone.syncer = syncer(1);
    let mut tablet = device(2);
    phone.sync(&second);
    let report = tablet.sync(&second);

    assert!(report.stalls.is_empty(), "{:?}", report.stalls);
    assert_eq!(
        tablet.store.transactions_for_account(account.id).unwrap(),
        phone.store.transactions_for_account(account.id).unwrap()
    );
    assert_eq!(
        tablet.store.transactions_for_account(account.id).unwrap()[0].id,
        spent.id
    );
}

#[test]
fn an_own_entry_waiting_on_a_refused_one_does_not_stop_the_device() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    let backup = phone._directory.path().join("moneytrack.backup");
    phone
        .store
        .back_up(&backup, "correct horse battery")
        .unwrap();
    // One entry: an account and a limit that will conflict. The next: a row on that account.
    let food = spending(&phone.store)[0];
    let account = phone.store.create_account(&wallet(0)).unwrap();
    weekly_limit(&phone.store, food, date!(2026 - 12 - 01));
    phone.sync(&folder);
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone.sync(&folder);
    weekly_limit(&mac.store, food, date!(2026 - 12 - 01));
    mac.sync(&folder);

    phone
        .store
        .restore(&backup, "correct horse battery")
        .unwrap();
    phone.syncer = Syncer::resume(
        slot(1),
        all_slots(),
        phone.store.sync_positions().unwrap(),
        ledger_key(),
    );
    let later = phone.store.create_account(&wallet(0)).unwrap();
    let report = phone.sync(&folder);

    assert!(report.restarted);
    assert_eq!(report.blocked, None);
    assert!(phone.store.unsent(usize::MAX).unwrap().is_empty());
    let sent: Vec<uuid::Uuid> = log_in(&folder, 1)
        .entries_after(0)
        .flat_map(|entry| entry.rows.iter().map(Row::id))
        .collect();
    assert!(sent.contains(later.id.as_uuid()));
    assert!(
        sent.contains(account.id.as_uuid()),
        "the refused entry was carried"
    );
}

#[test]
fn a_refused_own_entry_applies_here_once_the_conflict_is_settled_elsewhere() {
    let folder = Folder::default();
    let (mut phone, mut mac) = (device(1), device(2));
    let backup = phone._directory.path().join("moneytrack.backup");
    phone
        .store
        .back_up(&backup, "correct horse battery")
        .unwrap();
    let food = spending(&phone.store)[0];
    weekly_limit(&phone.store, food, date!(2026 - 12 - 01));
    let phones_limit = phone.store.budgets().unwrap()[0].id;
    phone.sync(&folder);
    weekly_limit(&mac.store, food, date!(2026 - 12 - 01));
    let macs_limit = mac.store.budgets().unwrap()[0].id;
    mac.sync(&folder);
    phone
        .store
        .restore(&backup, "correct horse battery")
        .unwrap();
    phone.syncer = Syncer::resume(
        slot(1),
        all_slots(),
        phone.store.sync_positions().unwrap(),
        ledger_key(),
    );
    phone.sync(&folder);

    // The Mac's person removes their limit; the phone's can now stand everywhere.
    mac.clock.advance(Duration::hours(1));
    mac.store.delete_budget(macs_limit).unwrap();
    mac.sync(&folder);
    let settled = phone.sync(&folder);
    let report = phone.sync(&folder);

    assert!(
        settled
            .applied
            .iter()
            .any(|applied| applied.inserted + applied.replaced > 0),
        "the sync that applied the carried limit says so: {:?}",
        settled.applied
    );
    assert!(report.applied.is_empty(), "nothing new the next time");
    assert!(report.stalls.is_empty(), "{:?}", report.stalls);
    let live =
        |store: &Store| -> Vec<_> { store.budgets().unwrap().iter().map(|b| b.id).collect() };
    assert_eq!(live(&phone.store), vec![phones_limit]);
    assert_eq!(live(&mac.store), vec![phones_limit]);
}
