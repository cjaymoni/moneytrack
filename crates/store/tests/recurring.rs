//! Repeating rows on the device: a series, the year of rows it writes, topping up, stopping.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{cedis, spend, store, wallet};
use mt_core::enums::{Direction, RecurrenceFreq, TxSource, TxStatus};
use mt_core::ids::AccountId;
use mt_store::{AHEAD_DAYS, NewRecurring, Store, StoreError};
use time::macros::date;
use time::{Date, Duration, UtcOffset};

/// The store's clock reads 2026-11-15 09:00 UTC; today is that date in Accra.
const TODAY: Date = date!(2026 - 11 - 15);

fn rent(account_id: AccountId, starts_on: Date) -> NewRecurring {
    NewRecurring {
        account_id,
        direction: Direction::Out,
        amount: cedis(150_000),
        category_id: None,
        label: "Rent".to_owned(),
        counterparty: Some("  ".to_owned()),
        freq: RecurrenceFreq::Monthly,
        interval: 1,
        starts_on,
        ends_on: None,
        timezone: "Africa/Accra".to_owned(),
    }
}

fn rows(store: &Store, account_id: AccountId) -> Vec<mt_core::model::Transaction> {
    store.transactions_for_account(account_id).unwrap()
}

#[test]
fn a_series_writes_a_year_of_planned_rows() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();

    let rule = store
        .create_recurring(
            &rent(account.id, date!(2026 - 12 - 01)),
            TODAY,
            &UtcOffset::UTC,
        )
        .unwrap();

    let written = rows(&store, account.id);
    // The 1st of every month from December through to a year and a day from today.
    assert_eq!(written.len(), 12);
    assert!(written.iter().all(|row| row.status == TxStatus::Pending
        && row.source == TxSource::Recurring
        && row.recurring_id == Some(rule.id)));
    assert_eq!(
        rule.generated_through,
        Some(TODAY + Duration::days(AHEAD_DAYS))
    );
    assert_eq!(rule.by_month_day, Some(1));
    assert_eq!(
        rule.counterparty, None,
        "a blank counterparty is kept as none"
    );
}

#[test]
fn a_series_started_in_the_past_writes_the_dates_gone_as_planned() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();

    store
        .create_recurring(
            &rent(account.id, date!(2026 - 10 - 01)),
            TODAY,
            &UtcOffset::UTC,
        )
        .unwrap();

    let written = rows(&store, account.id);
    assert_eq!(written.len(), 14);
    assert!(written[0].status == TxStatus::Pending);
    assert_eq!(written[0].booked_at.date(), date!(2026 - 10 - 01));
}

#[test]
fn a_series_starting_more_than_a_year_back_is_refused() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();

    let refused = store.create_recurring(
        &rent(account.id, date!(2025 - 11 - 01)),
        TODAY,
        &UtcOffset::UTC,
    );

    assert!(
        matches!(refused, Err(StoreError::Invalid { .. })),
        "{refused:?}"
    );
    assert!(store.recurring_rules().unwrap().is_empty());
}

#[test]
fn a_series_of_nothing_is_refused() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let mut free = rent(account.id, TODAY);
    free.amount = cedis(0);

    assert!(matches!(
        store.create_recurring(&free, TODAY, &UtcOffset::UTC),
        Err(StoreError::Invalid { .. })
    ));
}

#[test]
fn topping_up_writes_only_once_a_series_falls_behind() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    store
        .create_recurring(
            &rent(account.id, date!(2026 - 12 - 01)),
            TODAY,
            &UtcOffset::UTC,
        )
        .unwrap();

    assert_eq!(
        store.top_up(TODAY, &UtcOffset::UTC).unwrap(),
        0,
        "a fresh series is far enough ahead"
    );
    // Six months on, the series is under 190 days ahead and gets its next stretch.
    let later = TODAY + Duration::days(200);
    let written = store.top_up(later, &UtcOffset::UTC).unwrap();

    assert!(written > 0);
    assert_eq!(
        store.top_up(later, &UtcOffset::UTC).unwrap(),
        0,
        "and not twice"
    );
    let dates: Vec<Date> = rows(&store, account.id)
        .iter()
        .map(|row| row.booked_at.date())
        .collect();
    let mut unique = dates.clone();
    unique.dedup();
    assert_eq!(dates, unique, "no date written twice");
}

#[test]
fn stopping_a_series_removes_only_what_is_still_to_come() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let rule = store
        .create_recurring(
            &rent(account.id, date!(2026 - 10 - 01)),
            TODAY,
            &UtcOffset::UTC,
        )
        .unwrap();
    let october = rows(&store, account.id)[0].id;
    store.mark_happened(october).unwrap();

    let removed = store.stop_recurring(rule.id).unwrap();

    let left = rows(&store, account.id);
    // October happened; November 1st is due and still planned. Both stay.
    assert_eq!(left.len(), 2);
    assert_eq!(removed, 12);
    assert_eq!(left[0].status, TxStatus::Confirmed);
    assert_eq!(left[1].status, TxStatus::Pending);
    assert!(store.recurring_rules().unwrap().is_empty());
    assert!(matches!(
        store.stop_recurring(rule.id),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn marking_a_planned_row_as_happened_settles_it_and_nothing_else() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let planned = store
        .record_transaction(&mt_store::NewTransaction {
            status: TxStatus::Pending,
            ..spend(account.id, 500)
        })
        .unwrap();

    let settled = store.mark_happened(planned.id).unwrap();

    assert_eq!(settled.status, TxStatus::Confirmed);
    assert_eq!(settled.booked_at, planned.booked_at);
    assert_eq!(settled.amount, planned.amount);
    assert_eq!(settled.source, planned.source);
    assert_eq!(
        store.mark_happened(planned.id).unwrap(),
        settled,
        "settling twice changes nothing"
    );
}
