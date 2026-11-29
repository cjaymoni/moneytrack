//! Budgets, series and marking a row as happened, through the calls an app makes.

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
use mt_ffi::enums::{BudgetLevel, BudgetPeriod, Direction, RecurrenceFreq, TxStatus};
use mt_ffi::plans::{ALL_SPENDING, NewBudgetDto, NewRecurringDto};
use mt_ffi::store::{Store, StoreError, open_store};
use mt_ffi::zone::ZoneDto;
use tempfile::TempDir;

fn key() -> Vec<u8> {
    (0u8..32).collect()
}

async fn store() -> (Arc<Store>, TempDir) {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("ledger.db");
    let store = open_store(path.to_string_lossy().into_owned(), key())
        .await
        .unwrap();
    store.seed_categories().await.unwrap();
    (store, directory)
}

fn monthly_limit(minor: i64) -> NewBudgetDto {
    NewBudgetDto {
        category_id: None,
        period: BudgetPeriod::Monthly,
        cap: money(minor),
        warn_at_bps: 8_000,
    }
}

#[tokio::test]
async fn a_budget_stands_where_its_spending_puts_it_now_and_with_what_is_planned() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();
    store
        .create_budget(monthly_limit(10_000), "2026-11-10".to_owned())
        .await
        .unwrap();
    let mut spent = transaction_input(&account.id, 8_500);
    spent.booked_at = "2026-11-05T09:00:00Z".to_owned();
    store.record_transaction(spent).await.unwrap();
    let mut planned = transaction_input(&account.id, 2_000);
    planned.booked_at = "2026-11-25T09:00:00Z".to_owned();
    planned.status = TxStatus::Pending;
    store.record_transaction(planned).await.unwrap();

    let views = store
        .budget_views("2026-11-10".to_owned(), ZoneDto::fixed(0))
        .await
        .unwrap();

    let view = &views[0];
    assert_eq!(view.name, ALL_SPENDING);
    let now = view.now.as_ref().unwrap();
    assert_eq!(now.spent, money(8_500));
    assert_eq!(now.level, BudgetLevel::Warning);
    let expected = view.expected.as_ref().unwrap();
    assert_eq!(expected.spent, money(10_500));
    assert_eq!(expected.level, BudgetLevel::Over);
}

#[tokio::test]
async fn a_budget_not_yet_running_has_no_standing() {
    let (store, _directory) = store().await;
    store
        .create_budget(monthly_limit(10_000), "2026-11-10".to_owned())
        .await
        .unwrap();

    let views = store
        .budget_views("2026-10-10".to_owned(), ZoneDto::fixed(0))
        .await
        .unwrap();

    assert!(views[0].now.is_none());
    assert!(views[0].expected.is_none());
}

#[tokio::test]
async fn a_changed_limit_and_a_removed_one_read_back() {
    let (store, _directory) = store().await;
    let budget = store
        .create_budget(monthly_limit(10_000), "2026-11-10".to_owned())
        .await
        .unwrap();

    let changed = store
        .change_budget(
            budget.id.clone(),
            money(12_000),
            9_000,
            "2026-11-12".to_owned(),
        )
        .await
        .unwrap();
    assert_eq!(changed.cap, money(12_000));
    store.delete_budget(changed.id).await.unwrap();

    assert!(
        store
            .budget_views("2026-11-12".to_owned(), ZoneDto::fixed(0))
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_series_writes_its_rows_and_says_when_it_next_falls() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();
    let series = NewRecurringDto {
        account_id: account.id.clone(),
        direction: Direction::Out,
        amount: money(150_000),
        category_id: None,
        label: "Rent".to_owned(),
        counterparty: None,
        freq: RecurrenceFreq::Monthly,
        interval: 1,
        starts_on: "2026-12-01".to_owned(),
        ends_on: None,
        offset_seconds: 0,
    };

    let rule = store
        .create_recurring(series, "2026-11-10".to_owned())
        .await
        .unwrap();
    let views = store
        .recurring_views("2026-11-10".to_owned())
        .await
        .unwrap();
    let rows = store
        .transactions_for_account(account.id.clone())
        .await
        .unwrap();

    assert_eq!(views[0].rule.id, rule.id);
    assert_eq!(views[0].account_name, "Wallet");
    assert_eq!(views[0].next_on.as_deref(), Some("2026-12-01"));
    assert_eq!(rows.len(), 12);
    assert_eq!(
        store.top_up("2026-11-10".to_owned()).await.unwrap().written,
        0
    );

    let first = rows[0].id.clone();
    assert_eq!(
        store.mark_happened(first).await.unwrap().status,
        TxStatus::Confirmed
    );
    assert_eq!(store.stop_recurring(rule.id).await.unwrap(), 11);
}

fn rent(account_id: &str, starts_on: &str, offset_seconds: i32) -> NewRecurringDto {
    NewRecurringDto {
        account_id: account_id.to_owned(),
        direction: Direction::Out,
        amount: money(150_000),
        category_id: None,
        label: "Rent".to_owned(),
        counterparty: None,
        freq: RecurrenceFreq::Monthly,
        interval: 1,
        starts_on: starts_on.to_owned(),
        ends_on: None,
        offset_seconds,
    }
}

#[tokio::test]
async fn a_first_date_more_than_a_year_back_says_why() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();

    let refused = store
        .create_recurring(
            rent(&account.id, "2025-11-01", 3_600),
            "2026-11-29".to_owned(),
        )
        .await;

    match refused {
        Err(StoreError::Invalid { reason, .. }) => {
            assert!(reason.contains("more than a year ago"), "{reason}")
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_series_made_an_hour_east_keeps_that_zone() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();

    let rule = store
        .create_recurring(
            rent(&account.id, "2026-12-01", 3_600),
            "2026-11-10".to_owned(),
        )
        .await
        .unwrap();

    assert_eq!(rule.timezone, "UTC+01:00");
    let first = store
        .transactions_for_account(account.id)
        .await
        .unwrap()
        .remove(0);
    assert_eq!(first.booked_at, "2026-11-30T23:00:00Z");
}
