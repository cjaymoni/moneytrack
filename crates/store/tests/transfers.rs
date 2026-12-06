//! Moving money between a person's own accounts: two rows, written, settled and deleted as one.

#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{NOW, cedis, spend, store, wallet};
use mt_core::enums::{AccountKind, Direction, TxStatus};
use mt_core::ids::{AccountId, TransferId};
use mt_core::ledger::BalanceBasis;
use mt_core::money::{Currency, Money};
use mt_store::{NewAccount, NewTransfer, Store, StoreError};
use time::Duration;
use uuid::Uuid;

fn two_accounts(store: &Store) -> (AccountId, AccountId) {
    let momo = store.create_account(&wallet(100_000)).unwrap();
    let bank = store
        .create_account(&NewAccount {
            name: "GCB".to_owned(),
            kind: AccountKind::Bank,
            ..wallet(20_000)
        })
        .unwrap();
    (momo.id, bank.id)
}

fn move_of(from: AccountId, to: AccountId, minor: i64) -> NewTransfer {
    NewTransfer {
        from,
        to,
        amount: cedis(minor),
        booked_at: NOW,
        label: "MoMo to GCB".to_owned(),
        note: None,
        status: TxStatus::Confirmed,
    }
}

#[test]
fn a_move_writes_two_legs_sharing_one_transfer() {
    let (store, _directory) = store();
    let (momo, bank) = two_accounts(&store);

    let [out, into] = store.record_transfer(&move_of(momo, bank, 50_000)).unwrap();

    assert_eq!(out.transfer_id, into.transfer_id);
    assert!(out.transfer_id.is_some());
    assert_eq!((out.account_id, out.direction), (momo, Direction::Out));
    assert_eq!((into.account_id, into.direction), (bank, Direction::In));
    assert_eq!(
        store
            .account_balance(momo, BalanceBasis::Confirmed)
            .unwrap(),
        cedis(50_000)
    );
    assert_eq!(
        store
            .account_balance(bank, BalanceBasis::Confirmed)
            .unwrap(),
        cedis(70_000)
    );
    assert_eq!(store.transactions().unwrap().len(), 2);
}

#[test]
fn a_move_is_never_waiting_to_be_sorted() {
    let (store, _directory) = store();
    let (momo, bank) = two_accounts(&store);
    store.record_transfer(&move_of(momo, bank, 50_000)).unwrap();
    assert!(store.uncategorised().unwrap().is_empty());
}

#[test]
fn a_move_needs_two_accounts_in_its_currency() {
    let (store, _directory) = store();
    let (momo, bank) = two_accounts(&store);
    let dollars = store
        .create_account(&NewAccount {
            name: "Savings".to_owned(),
            kind: AccountKind::Bank,
            currency: Currency::parse("USD").unwrap(),
            opening_balance: Money::new(0, Currency::parse("USD").unwrap()),
        })
        .unwrap();

    assert!(matches!(
        store.record_transfer(&move_of(momo, momo, 100)),
        Err(StoreError::Invalid { .. })
    ));
    assert!(matches!(
        store.record_transfer(&move_of(momo, dollars.id, 100)),
        Err(StoreError::Invalid { .. })
    ));
    assert!(matches!(
        store.record_transfer(&move_of(momo, bank, 0)),
        Err(StoreError::Invalid { .. })
    ));
    let stranger = AccountId::from_uuid(Uuid::now_v7());
    assert!(matches!(
        store.record_transfer(&move_of(momo, stranger, 100)),
        Err(StoreError::NotFound { .. })
    ));
    // Nothing half-written by any of them.
    assert!(store.transactions().unwrap().is_empty());
}

#[test]
fn a_planned_move_settles_both_sides_together() {
    let (store, _directory) = store();
    let (momo, bank) = two_accounts(&store);
    let [out, into] = store
        .record_transfer(&NewTransfer {
            booked_at: NOW + Duration::days(3),
            status: TxStatus::Pending,
            ..move_of(momo, bank, 50_000)
        })
        .unwrap();
    assert_eq!(
        store
            .account_balance(bank, BalanceBasis::Confirmed)
            .unwrap(),
        cedis(20_000)
    );

    store.settle_transfer(out.transfer_id.unwrap()).unwrap();

    let rows = store.transactions().unwrap();
    assert!(rows.iter().all(|row| row.status == TxStatus::Confirmed));
    assert!(rows.iter().any(|row| row.id == into.id));
    assert_eq!(
        store
            .account_balance(bank, BalanceBasis::Confirmed)
            .unwrap(),
        cedis(70_000)
    );
}

#[test]
fn a_move_is_deleted_as_a_pair_and_leaves_other_rows_alone() {
    let (store, _directory) = store();
    let (momo, bank) = two_accounts(&store);
    let fare = store.record_transaction(&spend(momo, 500)).unwrap();
    let [out, _] = store.record_transfer(&move_of(momo, bank, 50_000)).unwrap();

    store.delete_transfer(out.transfer_id.unwrap()).unwrap();

    let rows = store.transactions().unwrap();
    assert_eq!(
        rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![fare.id]
    );
    assert_eq!(
        store
            .account_balance(bank, BalanceBasis::Confirmed)
            .unwrap(),
        cedis(20_000)
    );
}

#[test]
fn an_unknown_move_is_not_found() {
    let (store, _directory) = store();
    let unknown = TransferId::from_uuid(Uuid::now_v7());
    assert!(matches!(
        store.delete_transfer(unknown),
        Err(StoreError::NotFound { .. })
    ));
    assert!(matches!(
        store.settle_transfer(unknown),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn one_leg_alone_is_still_refused() {
    let (store, _directory) = store();
    let (momo, bank) = two_accounts(&store);
    let [out, _] = store.record_transfer(&move_of(momo, bank, 50_000)).unwrap();
    assert!(matches!(
        store.delete_transaction(out.id),
        Err(StoreError::Invalid { .. })
    ));
}
