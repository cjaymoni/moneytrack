//! The reports, through the calls an app makes, over a real database.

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
use mt_ffi::store::{Store, StoreError, open_store};
use mt_ffi::zone::{ZoneDto, ZoneTransitionDto};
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

/// Writes one row into `account`.
async fn record(
    store: &Store,
    account: &str,
    direction: Direction,
    minor: i64,
    booked_at: &str,
    category: Option<String>,
) {
    let mut row = transaction_input(account, minor);
    row.direction = direction;
    row.booked_at = booked_at.to_owned();
    row.category_id = category;
    store.record_transaction(row).await.unwrap();
}

async fn category_named(store: &Store, name: &str) -> String {
    store
        .categories()
        .await
        .unwrap()
        .into_iter()
        .find(|category| category.name == name)
        .unwrap()
        .id
}

#[tokio::test]
async fn a_trend_counts_each_month_on_one_scale() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();
    record(
        &store,
        &account.id,
        Direction::In,
        400_000,
        "2026-10-01T09:00:00Z",
        None,
    )
    .await;
    record(
        &store,
        &account.id,
        Direction::Out,
        150_000,
        "2026-10-15T09:00:00Z",
        None,
    )
    .await;
    record(
        &store,
        &account.id,
        Direction::Out,
        20_000,
        "2026-11-03T09:00:00Z",
        None,
    )
    .await;

    let trends = store.trend(2026, 11, 2, ZoneDto::fixed(0)).await.unwrap();

    let trend = &trends[0];
    assert_eq!(trends.len(), 1);
    assert_eq!(trend.currency, "GHS");
    assert_eq!(
        trend
            .months
            .iter()
            .map(|m| m.month.as_str())
            .collect::<Vec<_>>(),
        ["2026-10", "2026-11"]
    );
    let october = &trend.months[0];
    assert_eq!(october.income, money(400_000));
    assert_eq!(october.spending, money(150_000));
    assert_eq!(october.net, money(250_000));
    // The top of the scale is at or above the largest bar, and the largest bar reaches it.
    assert!(october.income_level_bps > october.spending_level_bps);
    assert_eq!(trend.ticks[0].level_bps, 0);
    assert_eq!(trend.ticks.last().unwrap().level_bps, 10_000);
}

#[tokio::test]
async fn a_trend_of_too_many_months_is_refused() {
    let (store, _directory) = store().await;

    let refused = store.trend(2026, 11, 25, ZoneDto::fixed(0)).await;

    assert!(
        matches!(refused, Err(StoreError::Value { .. })),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_late_evening_row_lands_on_the_readers_own_date() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();
    // 23:30 in UTC on the 31st of October is already the 1st of November an hour east.
    record(
        &store,
        &account.id,
        Direction::Out,
        5_000,
        "2026-10-31T23:30:00Z",
        None,
    )
    .await;

    let in_accra = store.daily(2026, 11, ZoneDto::fixed(0)).await.unwrap();
    let in_lagos = store.daily(2026, 11, ZoneDto::fixed(3_600)).await.unwrap();

    assert_eq!(in_accra[0].days.len(), 30);
    assert_eq!(in_accra[0].total, money(0));
    assert_eq!(in_lagos[0].total, money(5_000));
    assert_eq!(in_lagos[0].days[0].date, "2026-11-01");
    assert_eq!(in_lagos[0].days[0].spending, money(5_000));
    // The scale rounds up to a whole step, so the day sits high on it but need not touch
    // the top; every other day sits at zero.
    assert!(in_lagos[0].days[0].level_bps > 5_000);
    assert!(in_lagos[0].days[1..].iter().all(|day| day.level_bps == 0));
}

#[tokio::test]
async fn a_breakdown_names_its_categories_and_labels_their_shares() {
    let (store, _directory) = store().await;
    let transport = category_named(&store, "Transport").await;
    let account = store.create_account(account_input(0)).await.unwrap();
    record(
        &store,
        &account.id,
        Direction::Out,
        7_500,
        "2026-11-03T09:00:00Z",
        Some(transport.clone()),
    )
    .await;
    record(
        &store,
        &account.id,
        Direction::Out,
        2_500,
        "2026-11-04T09:00:00Z",
        None,
    )
    .await;

    let breakdowns = store
        .breakdown(2026, 11, BalanceBasis::Confirmed, ZoneDto::fixed(0))
        .await
        .unwrap();

    let spending = &breakdowns[0].spending;
    assert_eq!(spending.total, money(10_000));
    assert_eq!(
        spending.lines[0].category_id.as_deref(),
        Some(transport.as_str())
    );
    assert_eq!(spending.lines[0].name.as_deref(), Some("Transport"));
    assert_eq!(spending.lines[0].share.label, "75%");
    assert_eq!(spending.lines[1].category_id, None);
    assert_eq!(spending.lines[1].share.label, "25%");
    assert_eq!(breakdowns[0].net, money(-10_000));
}

#[tokio::test]
async fn a_zone_table_that_stops_short_of_the_month_is_refused() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();
    record(
        &store,
        &account.id,
        Direction::Out,
        5_000,
        "2026-11-20T09:00:00Z",
        None,
    )
    .await;
    // Built for October only, so it cannot say what date a late-November row falls on.
    let october_only = ZoneDto {
        base_offset_seconds: 0,
        transitions: vec![ZoneTransitionDto {
            at: "2026-10-25T01:00:00Z".to_owned(),
            offset_seconds: 0,
        }],
        covers_from: Some("2026-09-29T00:00:00Z".to_owned()),
        covers_through: Some("2026-11-02T00:00:00Z".to_owned()),
    };

    let refused = store.daily(2026, 11, october_only).await;

    assert!(
        matches!(refused, Err(StoreError::Value { .. })),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_forecast_finds_the_row_that_runs_an_account_short() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(10_000)).await.unwrap();
    let mut rent = transaction_input(&account.id, 15_000);
    rent.booked_at = "2026-11-20T09:00:00Z".to_owned();
    rent.status = TxStatus::Pending;
    rent.label = "Rent".to_owned();
    let rent = store.record_transaction(rent).await.unwrap();

    let outlooks = store
        .outlook("2026-11-10T09:00:00Z".to_owned(), 30)
        .await
        .unwrap();

    let ahead = &outlooks[0];
    assert_eq!(outlooks.len(), 1);
    assert_eq!(ahead.start, money(10_000));
    assert_eq!(ahead.confirmed, money(10_000));
    assert_eq!(ahead.projected, money(-5_000));
    assert_eq!(ahead.points.len(), 1);
    assert_eq!(ahead.points[0].balance_after, money(-5_000));
    assert_eq!(ahead.low, money(-5_000));
    assert_eq!(ahead.low_transaction_id.as_deref(), Some(rent.id.as_str()));
    assert_eq!(ahead.shortfall, Shortfall::At);
    assert_eq!(
        ahead.shortfall_transaction_id.as_deref(),
        Some(rent.id.as_str())
    );
    // The scale always includes zero, and the low sits at its bottom.
    assert_eq!(ahead.points[0].level_bps, 0);
    assert!(ahead.zero_level_bps > 0);
}

#[tokio::test]
async fn a_forecast_of_no_days_is_refused() {
    let (store, _directory) = store().await;

    let refused = store.outlook("2026-11-10T09:00:00Z".to_owned(), 0).await;

    assert!(
        matches!(refused, Err(StoreError::Value { .. })),
        "{refused:?}"
    );
}

/// A table for a zone that shifts, built for November 2026 and a day either side.
fn november_table(base_offset_seconds: i32, covers_from: &str) -> ZoneDto {
    ZoneDto {
        base_offset_seconds,
        transitions: vec![ZoneTransitionDto {
            at: "2026-11-15T01:00:00Z".to_owned(),
            offset_seconds: base_offset_seconds,
        }],
        covers_from: Some(covers_from.to_owned()),
        covers_through: Some("2026-12-03T00:00:00Z".to_owned()),
    }
}

#[tokio::test]
async fn history_far_from_the_month_is_left_out_rather_than_refused() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();
    // A year before anything the table vouches for: it cannot land in November on any
    // calendar, so it must not make the report fail.
    record(
        &store,
        &account.id,
        Direction::Out,
        9_000,
        "2025-06-01T09:00:00Z",
        None,
    )
    .await;
    record(
        &store,
        &account.id,
        Direction::Out,
        5_000,
        "2026-11-20T09:00:00Z",
        None,
    )
    .await;

    let daily = store
        .daily(2026, 11, november_table(0, "2026-10-29T00:00:00Z"))
        .await
        .unwrap();

    assert_eq!(daily[0].total, money(5_000));
}

#[tokio::test]
async fn a_row_within_a_day_of_the_month_must_be_covered() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();
    // Late on the 31st in UTC could be the 1st somewhere east, so the table must answer
    // for it; this one starts vouching only after it.
    record(
        &store,
        &account.id,
        Direction::Out,
        5_000,
        "2026-10-31T23:30:00Z",
        None,
    )
    .await;

    let refused = store
        .daily(2026, 11, november_table(3_600, "2026-11-01T00:00:00Z"))
        .await;

    assert!(
        matches!(refused, Err(StoreError::Value { .. })),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_covered_row_within_a_day_lands_on_the_readers_date() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();
    record(
        &store,
        &account.id,
        Direction::Out,
        5_000,
        "2026-10-31T23:30:00Z",
        None,
    )
    .await;

    let daily = store
        .daily(2026, 11, november_table(3_600, "2026-10-29T00:00:00Z"))
        .await
        .unwrap();

    assert_eq!(daily[0].days[0].date, "2026-11-01");
    assert_eq!(daily[0].days[0].spending, money(5_000));
}
