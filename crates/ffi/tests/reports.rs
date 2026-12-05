//! A report on a period, through the calls an app makes, over a real database.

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

/// A November with a categorised spend, an uncategorised income, a pending row that must
/// stay out, and a row in December that must stay out too.
async fn november(store: &Store) -> String {
    let transport = category_named(store, "Transport").await;
    let account = store.create_account(account_input(0)).await.unwrap();

    let mut fare = transaction_input(&account.id, 7_500);
    fare.booked_at = "2026-11-03T09:00:00Z".to_owned();
    fare.category_id = Some(transport);
    fare.counterparty = Some("=cmd".to_owned());
    store.record_transaction(fare).await.unwrap();

    let mut pay = transaction_input(&account.id, 400_000);
    pay.direction = Direction::In;
    pay.label = "Salary, November".to_owned();
    pay.booked_at = "2026-11-01T08:00:00Z".to_owned();
    store.record_transaction(pay).await.unwrap();

    let mut pending = transaction_input(&account.id, 9_900);
    pending.status = TxStatus::Pending;
    pending.booked_at = "2026-11-10T09:00:00Z".to_owned();
    store.record_transaction(pending).await.unwrap();

    let mut later = transaction_input(&account.id, 1_000);
    later.booked_at = "2026-12-01T09:00:00Z".to_owned();
    store.record_transaction(later).await.unwrap();

    account.id
}

#[tokio::test]
async fn a_report_lists_what_happened_and_totals_it_as_the_breakdown_does() {
    let (store, _directory) = store().await;
    november(&store).await;

    let report = store
        .report(
            "2026-11-01".to_owned(),
            "2026-11-30".to_owned(),
            ZoneDto::fixed(0),
        )
        .await
        .unwrap();

    assert_eq!(report.starts_on, "2026-11-01");
    assert_eq!(report.ends_on, "2026-11-30");
    assert_eq!(report.sections.len(), 1);
    let section = &report.sections[0];
    let labels: Vec<&str> = section.rows.iter().map(|row| row.label.as_str()).collect();
    assert_eq!(labels, ["Salary, November", "Trotro"]);

    let fare = &section.rows[1];
    assert_eq!(fare.date, "2026-11-03");
    assert_eq!(fare.account, "Wallet");
    assert_eq!(fare.category.as_deref(), Some("Transport"));
    assert_eq!(fare.direction, Direction::Out);
    assert_eq!(fare.amount, money(7_500));
    assert!(!fare.is_transfer);

    let breakdowns = store
        .breakdown(2026, 11, BalanceBasis::Confirmed, ZoneDto::fixed(0))
        .await
        .unwrap();
    assert_eq!(section.breakdown, breakdowns[0]);
    assert_eq!(
        section.breakdown.spending.lines[0].name.as_deref(),
        Some("Transport")
    );
}

#[tokio::test]
async fn a_report_as_csv_is_the_same_rows_made_safe_for_a_spreadsheet() {
    let (store, _directory) = store().await;
    november(&store).await;

    let text = store
        .report_csv(
            "2026-11-01".to_owned(),
            "2026-11-30".to_owned(),
            ZoneDto::fixed(0),
        )
        .await
        .unwrap();

    let lines: Vec<&str> = text.split("\r\n").collect();
    assert_eq!(
        lines,
        [
            "\u{feff}Date,Account,Description,Payee,Category,Money in,Money out,Currency,Transfer,Note",
            "2026-11-01,Wallet,\"Salary, November\",,,4000.00,,GHS,,",
            "2026-11-03,Wallet,Trotro,'=cmd,Transport,,75.00,GHS,,",
            "",
        ]
    );
}

#[tokio::test]
async fn a_period_with_nothing_in_it_has_no_sections() {
    let (store, _directory) = store().await;
    november(&store).await;

    let report = store
        .report(
            "2026-06-01".to_owned(),
            "2026-06-30".to_owned(),
            ZoneDto::fixed(0),
        )
        .await
        .unwrap();

    assert!(report.sections.is_empty());
}

#[tokio::test]
async fn a_single_day_is_a_period() {
    let (store, _directory) = store().await;
    november(&store).await;

    let report = store
        .report(
            "2026-11-03".to_owned(),
            "2026-11-03".to_owned(),
            ZoneDto::fixed(0),
        )
        .await
        .unwrap();

    assert_eq!(report.sections[0].rows.len(), 1);
    assert_eq!(report.sections[0].rows[0].label, "Trotro");
}

#[tokio::test]
async fn a_whole_leap_year_is_allowed_and_a_day_more_is_refused() {
    let (store, _directory) = store().await;

    let leap_year = store
        .report(
            "2028-01-01".to_owned(),
            "2028-12-31".to_owned(),
            ZoneDto::fixed(0),
        )
        .await;
    assert!(leap_year.is_ok(), "{leap_year:?}");

    let too_long = store
        .report(
            "2028-01-01".to_owned(),
            "2029-01-01".to_owned(),
            ZoneDto::fixed(0),
        )
        .await;
    assert!(
        matches!(too_long, Err(StoreError::Value { .. })),
        "{too_long:?}"
    );
}

#[tokio::test]
async fn an_end_before_the_start_is_refused() {
    let (store, _directory) = store().await;

    let refused = store
        .report_csv(
            "2026-11-30".to_owned(),
            "2026-11-01".to_owned(),
            ZoneDto::fixed(0),
        )
        .await;

    assert!(
        matches!(refused, Err(StoreError::Value { .. })),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_date_that_will_not_read_is_refused() {
    let (store, _directory) = store().await;

    for (starts_on, ends_on) in [("2026-11-31", "2026-12-01"), ("2026-11-01", "soon")] {
        let refused = store
            .report(starts_on.to_owned(), ends_on.to_owned(), ZoneDto::fixed(0))
            .await;
        assert!(
            matches!(refused, Err(StoreError::Value { .. })),
            "{starts_on}..{ends_on}: {refused:?}"
        );
    }
}

#[tokio::test]
async fn a_zone_that_does_not_cover_the_period_is_refused() {
    let (store, _directory) = store().await;
    november(&store).await;
    let october_only = ZoneDto {
        base_offset_seconds: 0,
        transitions: vec![ZoneTransitionDto {
            at: "2026-10-25T01:00:00Z".to_owned(),
            offset_seconds: 0,
        }],
        covers_from: Some("2026-09-29T00:00:00Z".to_owned()),
        covers_through: Some("2026-11-02T00:00:00Z".to_owned()),
    };

    let refused = store
        .report(
            "2026-11-01".to_owned(),
            "2026-11-30".to_owned(),
            october_only,
        )
        .await;

    assert!(
        matches!(refused, Err(StoreError::Value { .. })),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_date_at_the_ends_of_the_calendar_is_refused_not_a_crash() {
    let (store, _directory) = store().await;

    for (starts_on, ends_on) in [("9999-12-31", "9999-12-31"), ("-9999-01-01", "-9999-01-01")] {
        let refused = store
            .report(starts_on.to_owned(), ends_on.to_owned(), ZoneDto::fixed(0))
            .await;
        assert!(
            matches!(refused, Err(StoreError::Value { .. })),
            "{starts_on}..{ends_on}: {refused:?}"
        );
    }
}
