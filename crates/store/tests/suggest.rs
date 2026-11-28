//! Proposing a category for a row being typed, from this device's own history.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{NOW, spend, store, wallet};
use mt_core::categorise::Basis;
use mt_core::enums::Direction;
use mt_core::ids::CategoryId;
use mt_store::{NewTransaction, Store};
use time::Duration;

fn category(store: &Store, name: &str) -> CategoryId {
    store
        .categories()
        .unwrap()
        .into_iter()
        .find(|category| category.name == name)
        .unwrap_or_else(|| panic!("no starter called {name}"))
        .id
}

#[test]
fn a_label_seen_before_brings_back_its_category() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let transport = category(&store, "Transport");
    let account = store.create_account(&wallet(10_000)).unwrap();
    store
        .record_transaction(&NewTransaction {
            category_id: Some(transport),
            ..spend(account.id, 500)
        })
        .unwrap();

    let suggestion = store
        .suggest_category("trotro", None, Direction::Out)
        .unwrap();

    assert_eq!(suggestion.verdict.category_id, Some(transport));
    assert!(matches!(suggestion.verdict.basis, Basis::History(_)));
    assert!(suggestion.skipped_rules.is_empty());
}

#[test]
fn nothing_is_proposed_for_a_label_never_seen() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();

    let suggestion = store
        .suggest_category("Waakye", None, Direction::Out)
        .unwrap();

    assert_eq!(suggestion.verdict.category_id, None);
    assert_eq!(suggestion.verdict.basis, Basis::Unmatched);
}

#[test]
fn the_counterparty_outranks_the_label() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let food = category(&store, "Food & groceries");
    let airtime = category(&store, "Airtime & data");
    let account = store.create_account(&wallet(10_000)).unwrap();
    store
        .record_transaction(&NewTransaction {
            label: "Top-up".to_owned(),
            category_id: Some(food),
            ..spend(account.id, 500)
        })
        .unwrap();
    store
        .record_transaction(&NewTransaction {
            label: "Something".to_owned(),
            counterparty: Some("MTN".to_owned()),
            category_id: Some(airtime),
            ..spend(account.id, 500)
        })
        .unwrap();

    let suggestion = store
        .suggest_category("Top-up", Some("MTN"), Direction::Out)
        .unwrap();

    assert_eq!(suggestion.verdict.category_id, Some(airtime));
}

#[test]
fn the_most_recent_filing_wins() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let food = category(&store, "Food & groceries");
    let eating_out = category(&store, "Eating out");
    let account = store.create_account(&wallet(10_000)).unwrap();
    for (when, filed) in [
        (NOW - Duration::days(3), food),
        (NOW - Duration::days(1), eating_out),
    ] {
        store
            .record_transaction(&NewTransaction {
                label: "Waakye".to_owned(),
                booked_at: when,
                category_id: Some(filed),
                ..spend(account.id, 500)
            })
            .unwrap();
    }

    let suggestion = store
        .suggest_category("Waakye", None, Direction::Out)
        .unwrap();

    assert_eq!(suggestion.verdict.category_id, Some(eating_out));
}

#[test]
fn a_category_of_the_other_kind_is_not_proposed() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let family = category(&store, "Family & support");
    let account = store.create_account(&wallet(10_000)).unwrap();
    // Money in that someone once filed under a spending category.
    store
        .record_transaction(&NewTransaction {
            label: "Kofi".to_owned(),
            direction: Direction::In,
            category_id: Some(family),
            ..spend(account.id, 500)
        })
        .unwrap();

    let money_in = store.suggest_category("Kofi", None, Direction::In).unwrap();
    let money_out = store
        .suggest_category("Kofi", None, Direction::Out)
        .unwrap();

    assert_eq!(
        money_in.verdict.category_id, None,
        "a spending category proposed for money in"
    );
    assert_eq!(money_out.verdict.category_id, Some(family));
}
