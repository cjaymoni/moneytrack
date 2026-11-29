//! Proposing a category for a row being typed, from this device's own history.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{NOW, change_directly, spend, store, wallet};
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
fn a_misfiled_row_teaches_neither_direction() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let family = category(&store, "Family & support");
    let account = store.create_account(&wallet(10_000)).unwrap();
    // Money in filed under a spending category. This store refuses to write one, but a
    // row synced from an older client could arrive like it, so it is planted directly.
    let row = store
        .record_transaction(&NewTransaction {
            label: "Kofi".to_owned(),
            category_id: Some(family),
            ..spend(account.id, 500)
        })
        .unwrap();
    let store = change_directly(
        store,
        &directory,
        &format!(
            "UPDATE transactions SET direction = 'in' WHERE id = '{}';",
            row.id
        ),
    );

    let money_in = store.suggest_category("Kofi", None, Direction::In).unwrap();
    let money_out = store
        .suggest_category("Kofi", None, Direction::Out)
        .unwrap();

    assert_eq!(
        money_in.verdict.category_id, None,
        "a spending category proposed for money in"
    );
    // The only Kofi row went the other way, so it says nothing about money out either.
    assert_eq!(money_out.verdict.category_id, None);
}

#[test]
fn someone_paid_both_ways_is_proposed_the_filing_for_this_way() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let received = category(&store, "Gifts & support received");
    let family = category(&store, "Family & support");
    let account = store.create_account(&wallet(10_000)).unwrap();
    // Money in from Kofi last week; money out to Kofi yesterday, which is the newer row.
    for (when, direction, filed) in [
        (NOW - Duration::days(7), Direction::In, received),
        (NOW - Duration::days(1), Direction::Out, family),
    ] {
        store
            .record_transaction(&NewTransaction {
                label: "Kofi".to_owned(),
                counterparty: Some("Kofi".to_owned()),
                direction,
                booked_at: when,
                category_id: Some(filed),
                ..spend(account.id, 500)
            })
            .unwrap();
    }

    let money_in = store
        .suggest_category("Kofi", Some("Kofi"), Direction::In)
        .unwrap();
    let money_out = store
        .suggest_category("Kofi", Some("Kofi"), Direction::Out)
        .unwrap();

    assert_eq!(money_in.verdict.category_id, Some(received));
    assert_eq!(money_out.verdict.category_id, Some(family));
}

#[test]
fn a_rule_of_the_other_kind_does_not_hide_the_history_beneath_it() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let airtime = category(&store, "Airtime & data");
    let refunds = category(&store, "Refunds");
    let account = store.create_account(&wallet(10_000)).unwrap();
    // A rule that files everything from MTN as airtime: right for money out, wrong for in.
    let store = change_directly(
        store,
        &directory,
        &format!(
            "INSERT INTO category_rules
                 (id, pattern, matched_field, category_id, created_at, updated_at, device_id)
             VALUES ('6f1c0e6a-3a43-4a4e-9a1e-2b3c4d5e6f70', 'MTN', 'counterparty', '{airtime}',
                     0, 0, '00000000-0000-0000-0000-000000000001');"
        ),
    );
    let out = store
        .suggest_category("Credit", Some("MTN"), Direction::Out)
        .unwrap();
    assert_eq!(
        out.verdict.category_id,
        Some(airtime),
        "the rule did not fire"
    );
    store
        .record_transaction(&NewTransaction {
            label: "Refund".to_owned(),
            counterparty: Some("MTN".to_owned()),
            direction: Direction::In,
            category_id: Some(refunds),
            ..spend(account.id, 500)
        })
        .unwrap();

    let money_in = store
        .suggest_category("Refund", Some("MTN"), Direction::In)
        .unwrap();

    assert_eq!(money_in.verdict.category_id, Some(refunds));
    assert!(matches!(money_in.verdict.basis, Basis::History(_)));
}

#[test]
fn a_deleted_category_is_not_proposed() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let transport = category(&store, "Transport");
    let account = store.create_account(&wallet(10_000)).unwrap();
    store
        .record_transaction(&NewTransaction {
            category_id: Some(transport),
            ..spend(account.id, 500)
        })
        .unwrap();
    let store = change_directly(
        store,
        &directory,
        &format!("UPDATE categories SET deleted_at = updated_at WHERE id = '{transport}';"),
    );

    let suggestion = store
        .suggest_category("trotro", None, Direction::Out)
        .unwrap();

    assert_eq!(suggestion.verdict.category_id, None);
    assert_eq!(suggestion.verdict.basis, Basis::Unmatched);
}

#[test]
fn a_broken_rule_is_reported_whichever_way_the_row_goes() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let airtime = category(&store, "Airtime & data");
    let salary = category(&store, "Salary");
    let refunds = category(&store, "Refunds");
    // One broken rule of each kind, and one pointing at a category since deleted.
    let store = change_directly(
        store,
        &directory,
        &format!(
            "INSERT INTO category_rules
                 (id, pattern, matched_field, category_id, is_regex, created_at, updated_at, device_id)
             VALUES
                 ('6f1c0e6a-3a43-4a4e-9a1e-2b3c4d5e6f71', '(', 'label', '{airtime}', 1, 0, 0,
                  '00000000-0000-0000-0000-000000000001'),
                 ('6f1c0e6a-3a43-4a4e-9a1e-2b3c4d5e6f72', '[', 'label', '{salary}', 1, 0, 0,
                  '00000000-0000-0000-0000-000000000001'),
                 ('6f1c0e6a-3a43-4a4e-9a1e-2b3c4d5e6f73', '*', 'label', '{refunds}', 1, 0, 0,
                  '00000000-0000-0000-0000-000000000001');
             UPDATE categories SET deleted_at = updated_at WHERE id = '{refunds}';"
        ),
    );

    let money_out = store
        .suggest_category("Credit", None, Direction::Out)
        .unwrap();
    let money_in = store
        .suggest_category("Credit", None, Direction::In)
        .unwrap();

    assert_eq!(
        money_out.skipped_rules.len(),
        3,
        "{:?}",
        money_out.skipped_rules
    );
    assert_eq!(money_in.skipped_rules, money_out.skipped_rules);
}
