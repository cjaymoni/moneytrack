//! Counts across devices: a count sets the balance, so two counts of one wallet correct it
//! once, and a row dated before a count is absorbed by it.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use common::{
    FixedClock, NOW, as_revision, cedis, key, ledger_file, raw_connection, spend, wallet,
};
use mt_core::enums::{Direction, TxSource, TxStatus};
use mt_core::ids::AccountId;
use mt_core::ledger::BalanceBasis;
use mt_core::model::Transaction;
use mt_core::money::Money;
use mt_store::{Change, ChangeObserver, NewTransaction, Store, Table};
use mt_sync::row::Row;
use tempfile::TempDir;
use time::Duration;

struct Device {
    store: Store,
    clock: Arc<FixedClock>,
    directory: TempDir,
}

fn device() -> Device {
    let clock = FixedClock::at(NOW);
    let directory = TempDir::new().unwrap();
    let store = Store::open_with(&ledger_file(&directory), &key(), clock.clone()).unwrap();
    Device {
        store,
        clock,
        directory,
    }
}

fn send(from: &Device, to: &Device) {
    let rows = from.store.unsent(usize::MAX).unwrap();
    to.store.apply_incoming(&rows).unwrap();
    from.store.mark_sent(&rows).unwrap();
}

fn exchange(phone: &Device, mac: &Device) {
    send(phone, mac);
    send(mac, phone);
}

/// A phone with a wallet that opened at 500.00 and spent 120.00 yesterday, and a Mac that
/// has both.
fn phone_and_mac() -> (Device, Device, AccountId) {
    let (phone, mac) = (device(), device());
    let account = phone.store.create_account(&wallet(50_000)).unwrap();
    phone
        .store
        .record_transaction(&NewTransaction {
            booked_at: NOW - Duration::days(1),
            ..spend(account.id, 12_000)
        })
        .unwrap();
    send(&phone, &mac);
    (phone, mac, account.id)
}

fn balance(device: &Device, account: AccountId) -> Money {
    device
        .store
        .account_balance(account, BalanceBasis::Confirmed)
        .unwrap()
}

fn adjustments(device: &Device, account: AccountId) -> Vec<Transaction> {
    device
        .store
        .transactions_for_account(account)
        .unwrap()
        .into_iter()
        .filter(|row| row.source == TxSource::Adjustment)
        .collect()
}

fn signed(row: &Transaction) -> i64 {
    row.signed_amount().unwrap().minor()
}

#[test]
fn two_devices_counting_one_wallet_correct_it_once() {
    let (phone, mac, account) = phone_and_mac();
    phone.store.reconcile(account, cedis(34_000), NOW).unwrap();
    mac.clock.advance(Duration::minutes(5));
    mac.store
        .reconcile(account, cedis(34_000), NOW + Duration::minutes(5))
        .unwrap();

    exchange(&phone, &mac);

    for device in [&phone, &mac] {
        assert_eq!(balance(device, account), cedis(34_000));
        let counts: Vec<i64> = adjustments(device, account).iter().map(signed).collect();
        assert_eq!(
            counts,
            vec![-4_000, 0],
            "the second count found nothing to correct"
        );
    }
    assert_eq!(adjustments(&phone, account), adjustments(&mac, account));
    // Working the amounts out again was not an edit: nothing is waiting to be sent.
    assert!(phone.store.unsent(usize::MAX).unwrap().is_empty());
    assert!(mac.store.unsent(usize::MAX).unwrap().is_empty());
}

#[test]
fn a_row_from_another_device_dated_before_a_count_is_absorbed() {
    let (phone, mac, account) = phone_and_mac();
    // Spent on the Mac an hour before the phone's count, not yet synced; and after it.
    mac.store
        .record_transaction(&NewTransaction {
            booked_at: NOW - Duration::hours(1),
            ..spend(account, 3_000)
        })
        .unwrap();
    mac.store
        .record_transaction(&NewTransaction {
            booked_at: NOW + Duration::hours(1),
            ..spend(account, 500)
        })
        .unwrap();
    let counted = phone.store.reconcile(account, cedis(34_000), NOW).unwrap();
    assert_eq!(signed(&counted.adjustment.unwrap()), -4_000);

    exchange(&phone, &mac);

    for device in [&phone, &mac] {
        // The count already held the 30.00 the Mac spent before it: the gap shrinks to 10.00,
        // and only the spend after it comes off.
        let counts: Vec<i64> = adjustments(device, account).iter().map(signed).collect();
        assert_eq!(counts, vec![-1_000]);
        assert_eq!(balance(device, account), cedis(33_500));
    }
}

#[test]
fn a_changed_count_is_not_sent_and_keeps_its_stamps() {
    let (phone, mac, account) = phone_and_mac();
    phone.store.reconcile(account, cedis(34_000), NOW).unwrap();
    send(&phone, &mac);
    let before = adjustments(&mac, account).remove(0);
    phone
        .store
        .record_transaction(&NewTransaction {
            booked_at: NOW - Duration::hours(1),
            ..spend(account, 3_000)
        })
        .unwrap();

    send(&phone, &mac);

    let after = adjustments(&mac, account).remove(0);
    assert_eq!(signed(&after), -1_000);
    assert_eq!(after.sync, before.sync);
    assert!(mac.store.unsent(usize::MAX).unwrap().is_empty());
}

#[test]
fn deleting_a_row_before_a_count_leaves_the_count_standing() {
    let (phone, _mac, account) = phone_and_mac();
    let lunch = phone
        .store
        .record_transaction(&NewTransaction {
            booked_at: NOW - Duration::hours(1),
            ..spend(account, 3_000)
        })
        .unwrap();
    phone.store.reconcile(account, cedis(34_000), NOW).unwrap();

    phone.store.delete_transaction(lunch.id).unwrap();

    assert_eq!(balance(&phone, account), cedis(34_000));
    let counts: Vec<i64> = adjustments(&phone, account).iter().map(signed).collect();
    assert_eq!(counts, vec![-4_000]);
}

#[test]
fn a_planned_row_marked_as_happened_before_a_count_is_absorbed() {
    let (phone, _mac, account) = phone_and_mac();
    let bill = phone
        .store
        .record_transaction(&NewTransaction {
            booked_at: NOW - Duration::hours(1),
            status: TxStatus::Pending,
            ..spend(account, 3_000)
        })
        .unwrap();
    phone.store.reconcile(account, cedis(34_000), NOW).unwrap();

    phone.store.mark_happened(bill.id).unwrap();

    assert_eq!(balance(&phone, account), cedis(34_000));
    let counts: Vec<i64> = adjustments(&phone, account).iter().map(signed).collect();
    assert_eq!(counts, vec![-1_000]);
}

#[test]
fn a_count_written_now_says_what_the_store_holds() {
    let (phone, _mac, account) = phone_and_mac();

    let counted = phone.store.reconcile(account, cedis(40_000), NOW).unwrap();

    let written = counted.adjustment.unwrap();
    assert_eq!(written.counted, Some(cedis(40_000)));
    assert_eq!(
        (written.direction, written.amount),
        (Direction::In, cedis(2_000))
    );
    assert_eq!(adjustments(&phone, account), vec![written]);
}

struct Recorder(Mutex<Vec<Vec<Table>>>);

impl ChangeObserver for Recorder {
    fn changed(&self, change: &Change) {
        self.0.lock().unwrap().push(change.tables.clone());
    }
}

#[test]
fn an_opening_balance_changed_elsewhere_moves_the_count_and_says_so() {
    let (phone, mac, account) = phone_and_mac();
    mac.store.reconcile(account, cedis(34_000), NOW).unwrap();
    send(&mac, &phone);
    let mut opened = match phone
        .store
        .accounts()
        .unwrap()
        .into_iter()
        .find(|row| row.id == account)
    {
        Some(row) => row,
        None => panic!("the phone has the wallet"),
    };
    opened.opening_balance = cedis(60_000);
    opened.sync.updated_at += Duration::minutes(1);
    let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
    mac.store.subscribe(recorder.clone()).unwrap();

    mac.store.apply_incoming(&[Row::Account(opened)]).unwrap();

    assert_eq!(balance(&mac, account), cedis(34_000));
    let counts: Vec<i64> = adjustments(&mac, account).iter().map(signed).collect();
    assert_eq!(counts, vec![-14_000]);
    let told = recorder.0.lock().unwrap().clone();
    assert_eq!(told.len(), 1);
    assert!(told[0].contains(&Table::Accounts) && told[0].contains(&Table::Transactions));
}

/// Every row's signed amount, by id, as stored.
fn signed_by_id(connection: &rusqlite::Connection) -> BTreeMap<String, i64> {
    connection
        .prepare(
            "SELECT id, CASE direction WHEN 'in' THEN amount_minor ELSE -amount_minor END
             FROM transactions",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn a_file_from_before_revision_4_gets_the_counts_its_adjustments_settled() {
    let phone = device();
    let account = phone.store.create_account(&wallet(10_000)).unwrap().id;
    let at = |hours: i64| NOW + Duration::hours(hours);
    phone
        .store
        .record_transaction(&NewTransaction {
            booked_at: at(0),
            ..spend(account, 2_000)
        })
        .unwrap();
    phone.store.reconcile(account, cedis(5_000), at(1)).unwrap();
    phone
        .store
        .record_transaction(&NewTransaction {
            booked_at: at(2),
            ..spend(account, 1_000)
        })
        .unwrap();
    let dropped = phone.store.reconcile(account, cedis(3_000), at(3)).unwrap();
    phone
        .store
        .delete_transaction(dropped.adjustment.unwrap().id)
        .unwrap();
    let last = phone
        .store
        .reconcile(account, cedis(4_500), at(4))
        .unwrap()
        .adjustment
        .unwrap();
    // Booked at the very instant of the last count, and recorded after it. An older build
    // walked it after the count; a count now covers its whole instant, and the count filled
    // in is the balance it leaves, so no balance moves.
    phone
        .store
        .record_transaction(&NewTransaction {
            booked_at: at(4),
            ..spend(account, 200)
        })
        .unwrap();
    let unsent_before = phone.store.unsent(usize::MAX).unwrap().len();
    let Device {
        store, directory, ..
    } = phone;
    drop(store);
    let legacy = raw_connection(&directory);
    as_revision(&legacy, 3);
    // An older build never worked a count out again: the last one still says the gap it
    // was written with, before the 2.00 booked at its instant.
    legacy
        .execute(
            "UPDATE transactions SET direction = ?2, amount_minor = ?3 WHERE id = ?1",
            rusqlite::params![
                last.id.to_string(),
                last.direction.as_str(),
                last.amount.minor()
            ],
        )
        .unwrap();
    let before = signed_by_id(&legacy);
    drop(legacy);

    let store = Store::open_with(&ledger_file(&directory), &key(), FixedClock::at(NOW)).unwrap();

    let connection = raw_connection(&directory);
    let counts: Vec<(String, Option<i64>, bool)> = connection
        .prepare(
            "SELECT source, counted_minor, deleted_at IS NOT NULL FROM transactions
             ORDER BY booked_at, source = 'adjustment'",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        counts,
        vec![
            ("manual".to_owned(), None, false),
            ("adjustment".to_owned(), Some(5_000), false),
            ("manual".to_owned(), None, false),
            // Deleted: the balance it would have left.
            ("adjustment".to_owned(), Some(3_000), true),
            ("manual".to_owned(), None, false),
            ("adjustment".to_owned(), Some(4_300), false),
        ]
    );
    // No balance or amount moved, and nothing new is waiting to be sent.
    assert_eq!(signed_by_id(&connection), before);
    assert_eq!(
        store
            .account_balance(account, BalanceBasis::Confirmed)
            .unwrap(),
        cedis(4_300)
    );
    assert_eq!(store.unsent(usize::MAX).unwrap().len(), unsent_before);
}

#[test]
fn a_count_left_unsettled_is_put_right_when_the_file_opens() {
    let (phone, _mac, account) = phone_and_mac();
    let counted = phone.store.reconcile(account, cedis(34_000), NOW).unwrap();
    let id = counted.adjustment.unwrap().id;
    let Device {
        store, directory, ..
    } = phone;
    drop(store);
    // As if the app stopped between writing a row and settling the count after it.
    raw_connection(&directory)
        .execute(
            "UPDATE transactions SET direction = 'in', amount_minor = 99 WHERE id = ?1",
            [id.to_string()],
        )
        .unwrap();

    let store = Store::open_with(&ledger_file(&directory), &key(), FixedClock::at(NOW)).unwrap();

    let row = store
        .transactions_for_account(account)
        .unwrap()
        .into_iter()
        .find(|row| row.id == id)
        .unwrap();
    assert_eq!((row.direction, row.amount), (Direction::Out, cedis(4_000)));
    // Settling stamped nothing: the only row waiting to go is the count itself, which
    // this device wrote and never sent.
    let waiting: Vec<_> = store
        .unsent(usize::MAX)
        .unwrap()
        .iter()
        .map(Row::id)
        .collect();
    assert_eq!(waiting, vec![*id.as_uuid()]);
}
