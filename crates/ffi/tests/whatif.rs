//! Moving money between accounts, and asking the outlook what if, through the calls an app
//! makes, over a real database.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::sync::Arc;

use common::{account_input, money, transaction_input};
use mt_ffi::enums::{BalanceBasis, Direction, TxStatus};
use mt_ffi::insights::Shortfall;
use mt_ffi::scalar::MoneyDto;
use mt_ffi::store::{NewTransferDto, Store, StoreError, open_store};
use mt_ffi::whatif::{WhatIfDto, WhatIfKind};
use tempfile::TempDir;

const FROM: &str = "2026-11-10T09:00:00Z";

async fn store() -> (Arc<Store>, TempDir) {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("ledger.db");
    let store = open_store(path.to_string_lossy().into_owned(), (0u8..32).collect())
        .await
        .unwrap();
    store.seed_categories().await.unwrap();
    (store, directory)
}

fn transfer(from: &str, to: &str, minor: i64) -> NewTransferDto {
    NewTransferDto {
        from_account_id: from.to_owned(),
        to_account_id: to.to_owned(),
        amount: money(minor),
        booked_at: FROM.to_owned(),
        label: "To savings".to_owned(),
        note: None,
        status: TxStatus::Confirmed,
    }
}

async fn planned(
    store: &Store,
    account: &str,
    direction: Direction,
    minor: i64,
    booked_at: &str,
    label: &str,
) -> String {
    let mut row = transaction_input(account, minor);
    row.direction = direction;
    row.booked_at = booked_at.to_owned();
    row.status = TxStatus::Pending;
    row.label = label.to_owned();
    store.record_transaction(row).await.unwrap().id
}

async fn balance(store: &Store, account: &str) -> MoneyDto {
    store
        .account_balance(account.to_owned(), BalanceBasis::Confirmed)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_move_writes_both_sides_and_shifts_both_balances() {
    let (store, _directory) = store().await;
    let wallet = store.create_account(account_input(50_000)).await.unwrap();
    let savings = store.create_account(account_input(0)).await.unwrap();

    let legs = store
        .record_transfer(transfer(&wallet.id, &savings.id, 20_000))
        .await
        .unwrap();

    assert_eq!(legs.len(), 2);
    assert_eq!(legs[0].account_id, wallet.id);
    assert_eq!(legs[0].direction, Direction::Out);
    assert_eq!(legs[1].account_id, savings.id);
    assert_eq!(legs[1].direction, Direction::In);
    assert!(legs[0].transfer_id.is_some());
    assert_eq!(legs[0].transfer_id, legs[1].transfer_id);
    assert_eq!(legs[0].category_id, None);
    assert_eq!(balance(&store, &wallet.id).await, money(30_000));
    assert_eq!(balance(&store, &savings.id).await, money(20_000));
}

#[tokio::test]
async fn a_move_to_the_same_account_is_refused() {
    let (store, _directory) = store().await;
    let wallet = store.create_account(account_input(50_000)).await.unwrap();

    let refused = store
        .record_transfer(transfer(&wallet.id, &wallet.id, 20_000))
        .await;

    assert!(
        matches!(refused, Err(StoreError::Invalid { .. })),
        "{refused:?}"
    );
    assert_eq!(balance(&store, &wallet.id).await, money(50_000));
}

#[tokio::test]
async fn a_move_with_a_malformed_account_id_is_refused_by_name() {
    let (store, _directory) = store().await;
    let wallet = store.create_account(account_input(50_000)).await.unwrap();

    let refused = store
        .record_transfer(transfer(&wallet.id, "not-an-id", 20_000))
        .await;

    match refused {
        Err(StoreError::Value { reason }) => assert!(reason.contains("to_account_id"), "{reason}"),
        other => panic!("expected a value error, got {other:?}"),
    }
}

#[tokio::test]
async fn a_planned_move_settles_and_deletes_as_a_pair() {
    let (store, _directory) = store().await;
    let wallet = store.create_account(account_input(50_000)).await.unwrap();
    let savings = store.create_account(account_input(0)).await.unwrap();
    let mut planned_move = transfer(&wallet.id, &savings.id, 20_000);
    planned_move.status = TxStatus::Pending;
    let legs = store.record_transfer(planned_move).await.unwrap();
    let transfer_id = legs[0].transfer_id.clone().unwrap();

    store.settle_transfer(transfer_id.clone()).await.unwrap();
    assert_eq!(balance(&store, &savings.id).await, money(20_000));

    store.delete_transfer(transfer_id.clone()).await.unwrap();
    assert_eq!(balance(&store, &wallet.id).await, money(50_000));
    assert_eq!(balance(&store, &savings.id).await, money(0));
    let gone = store.delete_transfer(transfer_id).await;
    assert!(matches!(gone, Err(StoreError::NotFound { .. })), "{gone:?}");
}

#[tokio::test]
async fn paying_after_payday_lifts_the_low() {
    let (store, _directory) = store().await;
    let wallet = store.create_account(account_input(10_000)).await.unwrap();
    let rent = planned(
        &store,
        &wallet.id,
        Direction::Out,
        15_000,
        "2026-11-20T09:00:00Z",
        "Rent",
    )
    .await;
    planned(
        &store,
        &wallet.id,
        Direction::In,
        30_000,
        "2026-11-25T09:00:00Z",
        "Salary",
    )
    .await;

    let suggestions = store
        .what_if_suggestions(FROM.to_owned(), 30)
        .await
        .unwrap();
    let pay_after = suggestions
        .iter()
        .find(|suggestion| suggestion.kind == WhatIfKind::PayAfter)
        .expect("a pay-after suggestion");
    assert_eq!(pay_after.transaction.as_ref().unwrap().id, rent);
    assert_eq!(pay_after.income.as_ref().unwrap().label, "Salary");

    let base = store.outlook(FROM.to_owned(), 30).await.unwrap();
    let changed = store
        .outlook_what_if(FROM.to_owned(), 30, vec![pay_after.what_if.clone()])
        .await
        .unwrap();

    assert_eq!(base[0].shortfall, Shortfall::At);
    assert_eq!(base[0].low, money(-5_000));
    assert_eq!(changed[0].shortfall, Shortfall::None);
    assert_eq!(changed[0].low, money(10_000));
    // Nothing in the ledger moved.
    let again = store.outlook(FROM.to_owned(), 30).await.unwrap();
    assert_eq!(again, base);
}

#[tokio::test]
async fn skipping_a_planned_row_leaves_it_out() {
    let (store, _directory) = store().await;
    let wallet = store.create_account(account_input(10_000)).await.unwrap();
    let rent = planned(
        &store,
        &wallet.id,
        Direction::Out,
        15_000,
        "2026-11-20T09:00:00Z",
        "Rent",
    )
    .await;

    let changed = store
        .outlook_what_if(
            FROM.to_owned(),
            30,
            vec![WhatIfDto::Skip {
                transaction_id: rent,
            }],
        )
        .await
        .unwrap();

    assert!(changed[0].points.is_empty());
    assert_eq!(changed[0].low, money(10_000));
}

#[tokio::test]
async fn spending_less_adds_a_little_back_each_day() {
    let (store, _directory) = store().await;
    let wallet = store.create_account(account_input(10_000)).await.unwrap();

    let changed = store
        .outlook_what_if(
            FROM.to_owned(),
            10,
            vec![WhatIfDto::SpendLess {
                account_id: wallet.id.clone(),
                per_day: money(2_000),
            }],
        )
        .await
        .unwrap();

    assert_eq!(changed[0].points.len(), 10);
    assert_eq!(
        changed[0].points.last().unwrap().balance_after,
        money(30_000)
    );
}

#[tokio::test]
async fn a_what_if_on_a_row_that_already_happened_is_refused() {
    let (store, _directory) = store().await;
    let wallet = store.create_account(account_input(10_000)).await.unwrap();
    let spent = store
        .record_transaction(transaction_input(&wallet.id, 1_000))
        .await
        .unwrap();

    let refused = store
        .outlook_what_if(
            FROM.to_owned(),
            30,
            vec![WhatIfDto::Skip {
                transaction_id: spent.id,
            }],
        )
        .await;

    assert!(
        matches!(refused, Err(StoreError::Rule { .. })),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_ledger_with_nothing_planned_suggests_nothing() {
    let (store, _directory) = store().await;
    store.create_account(account_input(10_000)).await.unwrap();

    let suggestions = store
        .what_if_suggestions(FROM.to_owned(), 30)
        .await
        .unwrap();

    assert!(suggestions.is_empty());
}
