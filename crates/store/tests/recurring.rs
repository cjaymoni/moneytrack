//! Repeating rows on the device: a series, the year of rows it writes, topping up, stopping.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{cedis, change_directly, spend, store, wallet};
use mt_core::enums::{Direction, RecurrenceFreq, TxSource, TxStatus};
use mt_core::ids::AccountId;
use mt_store::{AHEAD_DAYS, NewRecurring, Store, StoreError};
use time::macros::date;
use time::{Date, Duration};
use uuid::Uuid;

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
        .create_recurring(&rent(account.id, date!(2026 - 12 - 01)), TODAY)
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
        .create_recurring(&rent(account.id, date!(2026 - 10 - 01)), TODAY)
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

    let refused = store.create_recurring(&rent(account.id, date!(2025 - 11 - 01)), TODAY);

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
        store.create_recurring(&free, TODAY),
        Err(StoreError::Invalid { .. })
    ));
}

#[test]
fn topping_up_writes_only_once_a_series_falls_behind() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    store
        .create_recurring(&rent(account.id, date!(2026 - 12 - 01)), TODAY)
        .unwrap();

    assert_eq!(
        store.top_up(TODAY).unwrap().written,
        0,
        "a fresh series is far enough ahead"
    );
    // Six months on, the series is under 190 days ahead and gets its next stretch.
    let later = TODAY + Duration::days(200);
    let written = store.top_up(later).unwrap().written;

    assert!(written > 0);
    assert_eq!(store.top_up(later).unwrap().written, 0, "and not twice");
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
        .create_recurring(&rent(account.id, date!(2026 - 10 - 01)), TODAY)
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

#[test]
fn a_series_in_another_currency_from_its_account_is_refused() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let mut dollars = rent(account.id, TODAY);
    dollars.amount =
        mt_core::money::Money::new(1_000, mt_core::money::Currency::parse("USD").unwrap());

    let refused = store.create_recurring(&dollars, TODAY);

    assert!(
        matches!(&refused, Err(StoreError::Invalid { reason, .. }) if reason.contains("account holds GHS")),
        "{refused:?}"
    );
}

#[test]
fn a_series_into_an_account_that_is_not_there_is_refused() {
    let (store, _directory) = store();

    let refused = store.create_recurring(&rent(AccountId::from(Uuid::now_v7()), TODAY), TODAY);

    assert!(
        matches!(
            refused,
            Err(StoreError::NotFound {
                entity: "account",
                ..
            })
        ),
        "{refused:?}"
    );
}

#[test]
fn a_series_filed_under_the_other_kind_is_refused() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let salary = store
        .categories()
        .unwrap()
        .into_iter()
        .find(|category| category.name == "Salary")
        .unwrap()
        .id;
    let account = store.create_account(&wallet(0)).unwrap();
    let mut misfiled = rent(account.id, TODAY);
    misfiled.category_id = Some(salary);

    let refused = store.create_recurring(&misfiled, TODAY);

    assert!(
        matches!(
            refused,
            Err(StoreError::Invalid {
                entity: "category",
                ..
            })
        ),
        "{refused:?}"
    );
}

#[test]
fn a_series_skipping_more_than_ninety_nine_periods_is_refused() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let mut rare = rent(account.id, TODAY);
    rare.interval = 100;

    assert!(matches!(
        store.create_recurring(&rare, TODAY),
        Err(StoreError::Invalid { .. })
    ));
    rare.interval = 0;
    assert!(matches!(
        store.create_recurring(&rare, TODAY),
        Err(StoreError::Invalid { .. })
    ));
}

#[test]
fn a_series_in_a_zone_no_client_writes_is_refused() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let mut london = rent(account.id, TODAY);
    london.timezone = "Europe/London".to_owned();

    assert!(matches!(
        store.create_recurring(&london, TODAY),
        Err(StoreError::Invalid { .. })
    ));
}

#[test]
fn a_series_lands_on_its_own_zone_s_midnight() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let mut lagos = rent(account.id, date!(2026 - 12 - 01));
    lagos.timezone = "UTC+01:00".to_owned();

    store.create_recurring(&lagos, TODAY).unwrap();

    // Midnight on the 1st in Lagos is 23:00 on the 30th in UTC.
    let first = rows(&store, account.id)[0].booked_at;
    assert_eq!(first, time::macros::datetime!(2026 - 11 - 30 23:00 UTC));
}

#[test]
fn one_series_that_will_not_top_up_does_not_stop_the_others() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let good = store
        .create_recurring(&rent(account.id, date!(2026 - 12 - 01)), TODAY)
        .unwrap();
    let broken = store
        .create_recurring(&rent(account.id, date!(2026 - 12 - 02)), TODAY)
        .unwrap();
    // As if synced from a client that wrote a zone nobody can read.
    let store = change_directly(
        store,
        &directory,
        &format!(
            "UPDATE recurring SET timezone = 'Mars/Olympus' WHERE id = '{}';",
            broken.id
        ),
    );

    let later = TODAY + Duration::days(200);
    let topped = store.top_up(later).unwrap();

    assert!(topped.written > 0);
    assert_eq!(topped.failed.len(), 1);
    assert_eq!(topped.failed[0].0, broken.id);
    assert!(
        store
            .recurring_rules()
            .unwrap()
            .iter()
            .any(|rule| rule.id == good.id
                && rule.generated_through == Some(later + Duration::days(AHEAD_DAYS)))
    );
}

#[test]
fn one_leg_of_a_transfer_is_not_settled_alone() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let planned = store
        .record_transaction(&mt_store::NewTransaction {
            status: TxStatus::Pending,
            ..spend(account.id, 500)
        })
        .unwrap();
    let store = change_directly(
        store,
        &directory,
        &format!(
            "UPDATE transactions SET transfer_id = '{}' WHERE id = '{}';",
            Uuid::now_v7(),
            planned.id
        ),
    );

    let refused = store.mark_happened(planned.id);

    assert!(
        matches!(refused, Err(StoreError::Invalid { .. })),
        "{refused:?}"
    );
    assert_eq!(rows(&store, account.id)[0].status, TxStatus::Pending);
}
