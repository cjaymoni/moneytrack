//! Budgets on the device: when a limit starts, what it overlaps, and changing one.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{FixedClock, NOW, cedis, key, store};
use mt_core::enums::BudgetPeriod;
use mt_core::ids::CategoryId;
use mt_store::{DEFAULT_WARN_BPS, NewBudget, Store, StoreError};
use tempfile::TempDir;
use time::macros::date;

fn named(store: &Store, name: &str) -> CategoryId {
    store
        .categories()
        .unwrap()
        .into_iter()
        .find(|category| category.name == name)
        .unwrap()
        .id
}

fn limit(category_id: Option<CategoryId>, period: BudgetPeriod, minor: i64) -> NewBudget {
    NewBudget {
        category_id,
        period,
        cap: cedis(minor),
        warn_at_bps: DEFAULT_WARN_BPS,
    }
}

#[test]
fn a_limit_counts_from_the_start_of_its_period() {
    let (store, _directory) = store();
    let today = date!(2026 - 11 - 15);

    let monthly = store
        .create_budget(&limit(None, BudgetPeriod::Monthly, 50_000), today)
        .unwrap();
    let yearly = store
        .create_budget(&limit(None, BudgetPeriod::Yearly, 500_000), today)
        .unwrap();
    let weekly = store
        .create_budget(&limit(None, BudgetPeriod::Weekly, 10_000), today)
        .unwrap();

    assert_eq!(monthly.starts_on, date!(2026 - 11 - 01));
    assert_eq!(yearly.starts_on, date!(2026 - 01 - 01));
    assert_eq!(weekly.starts_on, today);
    assert_eq!(monthly.ends_on, None);
    assert_eq!(store.budgets().unwrap().len(), 3);
}

#[test]
fn a_second_limit_on_the_same_scope_is_refused_in_plain_words() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let food = named(&store, "Food & groceries");
    let today = date!(2026 - 11 - 15);
    store
        .create_budget(&limit(Some(food), BudgetPeriod::Monthly, 50_000), today)
        .unwrap();

    let refused = store.create_budget(&limit(Some(food), BudgetPeriod::Monthly, 60_000), today);

    match refused {
        Err(StoreError::Invalid { reason, .. }) => {
            assert_eq!(
                reason,
                "there is already a monthly GHS cap on this; change that one instead"
            );
        }
        other => panic!("{other:?}"),
    }
    // A weekly limit on the same category is a different limit, and allowed.
    store
        .create_budget(&limit(Some(food), BudgetPeriod::Weekly, 10_000), today)
        .unwrap();
}

#[test]
fn a_limit_on_money_in_is_refused_by_the_store() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let salary = named(&store, "Salary");

    let refused = store.create_budget(
        &limit(Some(salary), BudgetPeriod::Monthly, 50_000),
        date!(2026 - 11 - 15),
    );

    assert!(
        matches!(
            refused,
            Err(StoreError::Invalid {
                entity: "budget",
                ..
            })
        ),
        "{refused:?}"
    );
}

#[test]
fn changing_a_limit_in_its_first_period_edits_it() {
    let (store, _directory) = store();
    let budget = store
        .create_budget(
            &limit(None, BudgetPeriod::Monthly, 50_000),
            date!(2026 - 11 - 15),
        )
        .unwrap();

    let changed = store
        .change_budget(budget.id, cedis(70_000), 9_000, date!(2026 - 11 - 20))
        .unwrap();

    assert_eq!(changed.id, budget.id);
    assert_eq!(changed.cap, cedis(70_000));
    assert_eq!(changed.warn_at_bps, 9_000);
    assert_eq!(store.budgets().unwrap(), vec![changed]);
}

#[test]
fn changing_a_limit_later_keeps_the_old_one_for_past_periods() {
    let (store, _directory) = store();
    let budget = store
        .create_budget(
            &limit(None, BudgetPeriod::Monthly, 50_000),
            date!(2026 - 09 - 10),
        )
        .unwrap();

    let changed = store
        .change_budget(
            budget.id,
            cedis(70_000),
            DEFAULT_WARN_BPS,
            date!(2026 - 11 - 15),
        )
        .unwrap();

    assert_ne!(changed.id, budget.id);
    assert_eq!(changed.starts_on, date!(2026 - 11 - 01));
    let budgets = store.budgets().unwrap();
    assert_eq!(budgets.len(), 2);
    let ended = budgets.iter().find(|each| each.id == budget.id).unwrap();
    assert_eq!(ended.ends_on, Some(date!(2026 - 10 - 31)));
    assert_eq!(ended.cap, cedis(50_000));
}

#[test]
fn a_limit_not_running_today_cannot_be_changed() {
    let (store, _directory) = store();
    let budget = store
        .create_budget(
            &limit(None, BudgetPeriod::Monthly, 50_000),
            date!(2026 - 11 - 15),
        )
        .unwrap();

    let refused = store.change_budget(
        budget.id,
        cedis(70_000),
        DEFAULT_WARN_BPS,
        date!(2026 - 10 - 01),
    );

    assert!(
        matches!(refused, Err(StoreError::Invalid { .. })),
        "{refused:?}"
    );
}

#[test]
fn a_removed_limit_is_gone_and_cannot_be_removed_twice() {
    let (store, _directory) = store();
    let budget = store
        .create_budget(
            &limit(None, BudgetPeriod::Monthly, 50_000),
            date!(2026 - 11 - 15),
        )
        .unwrap();

    store.delete_budget(budget.id).unwrap();

    assert!(store.budgets().unwrap().is_empty());
    assert!(matches!(
        store.delete_budget(budget.id),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn a_budget_reads_back_after_reopening() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("ledger.db");
    let store = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap();
    let budget = store
        .create_budget(
            &limit(None, BudgetPeriod::Yearly, 50_000),
            date!(2026 - 11 - 15),
        )
        .unwrap();
    drop(store);

    let reopened = Store::open_with(&path, &key(), FixedClock::at(NOW)).unwrap();

    assert_eq!(reopened.budgets().unwrap(), vec![budget]);
}

#[test]
fn two_weekly_limits_starting_on_different_days_of_the_same_week_overlap() {
    let (store, _directory) = store();
    store
        .create_budget(
            &limit(None, BudgetPeriod::Weekly, 10_000),
            date!(2026 - 11 - 15),
        )
        .unwrap();

    // A different start day, so the unique index on the start date cannot see it; only
    // the overlap check under the lock can.
    let refused = store.create_budget(
        &limit(None, BudgetPeriod::Weekly, 12_000),
        date!(2026 - 11 - 18),
    );

    assert!(
        matches!(refused, Err(StoreError::Invalid { .. })),
        "{refused:?}"
    );
    assert_eq!(store.budgets().unwrap().len(), 1);
}

#[test]
fn a_limit_on_money_in_says_why_in_a_budget_s_words() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let salary = named(&store, "Salary");

    let refused = store.create_budget(
        &limit(Some(salary), BudgetPeriod::Monthly, 50_000),
        date!(2026 - 11 - 15),
    );

    match refused {
        Err(StoreError::Invalid { reason, .. }) => assert_eq!(
            reason,
            "“Salary” is money coming in, and a budget limits spending"
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_limit_changed_into_another_currency_is_refused() {
    let (store, _directory) = store();
    let budget = store
        .create_budget(
            &limit(None, BudgetPeriod::Monthly, 50_000),
            date!(2026 - 11 - 15),
        )
        .unwrap();
    let dollars =
        mt_core::money::Money::new(1_000, mt_core::money::Currency::parse("USD").unwrap());

    let refused = store.change_budget(budget.id, dollars, DEFAULT_WARN_BPS, date!(2026 - 11 - 20));

    assert!(
        matches!(&refused, Err(StoreError::Invalid { reason, .. }) if reason.contains("budget is in GHS")),
        "{refused:?}"
    );
}

#[test]
fn a_changed_limit_carries_the_stamp_it_was_written_with() {
    let clock = FixedClock::at(NOW);
    let directory = TempDir::new().unwrap();
    let store =
        Store::open_with(&directory.path().join("ledger.db"), &key(), clock.clone()).unwrap();
    let budget = store
        .create_budget(
            &limit(None, BudgetPeriod::Monthly, 50_000),
            date!(2026 - 11 - 15),
        )
        .unwrap();
    clock.advance(time::Duration::hours(2));

    let changed = store
        .change_budget(
            budget.id,
            cedis(70_000),
            DEFAULT_WARN_BPS,
            date!(2026 - 11 - 20),
        )
        .unwrap();

    assert_eq!(changed.sync.updated_at, NOW + time::Duration::hours(2));
    assert_eq!(store.budgets().unwrap(), vec![changed]);
}
