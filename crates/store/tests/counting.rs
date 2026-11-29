//! Counting an account, changing the category list, and sorting rows with a learned rule.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{NOW, cedis, change_directly, spend, store, wallet};
use mt_core::enums::{BudgetPeriod, CategoryKind, Direction, MatchedField, TxSource, TxStatus};
use mt_core::ids::CategoryId;
use mt_store::{
    DEFAULT_WARN_BPS, Lesson, NewBudget, NewCategory, NewTransaction, Store, StoreError,
};
use time::Duration;
use time::macros::date;
use uuid::Uuid;

fn named(store: &Store, name: &str) -> CategoryId {
    store
        .categories()
        .unwrap()
        .into_iter()
        .find(|category| category.name == name)
        .unwrap()
        .id
}

fn spending(name: &str, parent_id: Option<CategoryId>) -> NewCategory {
    NewCategory {
        name: name.to_owned(),
        kind: CategoryKind::Expense,
        parent_id,
    }
}

// ---- Counting ----

#[test]
fn a_count_below_the_ledger_writes_one_adjustment_out() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(50_000)).unwrap();
    store
        .record_transaction(&NewTransaction {
            booked_at: NOW - Duration::days(1),
            ..spend(account.id, 12_000)
        })
        .unwrap();

    let counted = store.reconcile(account.id, cedis(34_000), NOW).unwrap();

    assert_eq!(counted.ledger, cedis(38_000));
    let adjustment = counted.adjustment.unwrap();
    assert_eq!(adjustment.direction, Direction::Out);
    assert_eq!(adjustment.amount, cedis(4_000));
    assert_eq!(adjustment.source, TxSource::Adjustment);
    assert_eq!(adjustment.status, TxStatus::Confirmed);
    assert_eq!(adjustment.label, "Balance updated to 340.00 GHS");
    assert_eq!(
        adjustment.note.as_deref(),
        Some("The balance here was 380.00 GHS; you entered 340.00.")
    );
    assert_eq!(adjustment.category_id, None);
}

#[test]
fn a_count_that_agrees_writes_nothing_and_planned_rows_are_not_counted() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(10_000)).unwrap();
    store
        .record_transaction(&NewTransaction {
            status: TxStatus::Pending,
            booked_at: NOW - Duration::days(1),
            ..spend(account.id, 3_000)
        })
        .unwrap();

    let counted = store.reconcile(account.id, cedis(10_000), NOW).unwrap();

    assert_eq!(counted.adjustment, None);
    assert_eq!(store.transactions_for_account(account.id).unwrap().len(), 1);
}

#[test]
fn a_count_in_another_currency_is_refused() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let dollars = mt_core::money::Money::new(100, mt_core::money::Currency::parse("USD").unwrap());

    assert!(matches!(
        store.reconcile(account.id, dollars, NOW),
        Err(StoreError::Invalid { .. })
    ));
}

#[test]
fn an_adjustment_is_undone_by_deleting_it() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let adjustment = store
        .reconcile(account.id, cedis(9_000), NOW)
        .unwrap()
        .adjustment
        .unwrap();

    store.delete_transaction(adjustment.id).unwrap();

    assert!(
        store
            .transactions_for_account(account.id)
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        store.delete_transaction(adjustment.id),
        Err(StoreError::NotFound { .. })
    ));
}

// ---- Categories ----

#[test]
fn a_category_goes_at_the_end_and_may_sit_inside_one_of_its_kind() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");

    let trotro = store
        .create_category(&spending("  Trotro  ", Some(transport)))
        .unwrap();

    assert_eq!(trotro.name, "Trotro");
    assert_eq!(trotro.parent_id, Some(transport));
    assert_eq!(store.categories().unwrap().last().unwrap().id, trotro.id);
    assert_eq!(trotro.sort_order, 18);
}

#[test]
fn a_category_inside_one_of_the_other_kind_or_two_deep_is_refused() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let salary = named(&store, "Salary");
    let transport = named(&store, "Transport");
    let trotro = store
        .create_category(&spending("Trotro", Some(transport)))
        .unwrap();

    match store.create_category(&spending("Bonus", Some(salary))) {
        Err(StoreError::Invalid { reason, .. }) => {
            assert_eq!(reason, "it is an income category and this one is expense")
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        store.create_category(&spending("Madina", Some(trotro.id))),
        Err(StoreError::Invalid { .. })
    ));
    assert!(matches!(
        store.create_category(&spending("   ", None)),
        Err(StoreError::Invalid { .. })
    ));
}

#[test]
fn a_category_is_renamed_and_nothing_else_changes() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");

    let renamed = store.rename_category(transport, "Getting around").unwrap();

    assert_eq!(renamed.name, "Getting around");
    assert_eq!(renamed.kind, CategoryKind::Expense);
    assert!(matches!(
        store.rename_category(transport, ""),
        Err(StoreError::Invalid { .. })
    ));
}

#[test]
fn deleting_a_category_moves_its_rows_and_rules_to_the_target() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let other = named(&store, "Other spending");
    let account = store.create_account(&wallet(10_000)).unwrap();
    let row = store
        .record_transaction(&NewTransaction {
            category_id: Some(transport),
            ..spend(account.id, 500)
        })
        .unwrap();
    let uncategorised = store
        .record_transaction(&NewTransaction {
            counterparty: Some("Uber".to_owned()),
            ..spend(account.id, 700)
        })
        .unwrap();
    store
        .file_many(
            &[uncategorised.id],
            Some(transport),
            Some(&Lesson {
                matched_field: MatchedField::Counterparty,
                pattern: "Uber".to_owned(),
            }),
        )
        .unwrap();

    store.delete_category(transport, Some(other)).unwrap();

    let rows = store.transactions_for_account(account.id).unwrap();
    assert!(
        rows.iter().all(|each| each.category_id == Some(other)),
        "{rows:?}"
    );
    assert!(
        !store
            .categories()
            .unwrap()
            .iter()
            .any(|category| category.id == transport)
    );
    let suggested = store
        .suggest_category("Ride", Some("Uber"), Direction::Out)
        .unwrap();
    assert_eq!(
        suggested.verdict.category_id,
        Some(other),
        "the learned rule moved too"
    );
    let _ = row;
}

#[test]
fn deleting_a_category_with_nowhere_to_go_leaves_rows_unfiled_and_drops_its_rules() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let account = store.create_account(&wallet(10_000)).unwrap();
    let row = store
        .record_transaction(&NewTransaction {
            counterparty: Some("Uber".to_owned()),
            ..spend(account.id, 700)
        })
        .unwrap();
    store
        .file_many(
            &[row.id],
            Some(transport),
            Some(&Lesson {
                matched_field: MatchedField::Counterparty,
                pattern: "Uber".to_owned(),
            }),
        )
        .unwrap();

    store.delete_category(transport, None).unwrap();

    assert_eq!(
        store.transactions_for_account(account.id).unwrap()[0].category_id,
        None
    );
    let suggested = store
        .suggest_category("Ride", Some("Uber"), Direction::Out)
        .unwrap();
    assert_eq!(
        suggested.verdict.category_id, None,
        "the rule went with the category"
    );
}

#[test]
fn a_category_with_subcategories_a_budget_or_a_bad_target_is_kept() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let food = named(&store, "Food & groceries");
    let salary = named(&store, "Salary");
    store
        .create_category(&spending("Trotro", Some(transport)))
        .unwrap();
    store
        .create_budget(
            &NewBudget {
                category_id: Some(food),
                period: BudgetPeriod::Monthly,
                cap: cedis(50_000),
                warn_at_bps: DEFAULT_WARN_BPS,
            },
            date!(2026 - 11 - 15),
        )
        .unwrap();

    let reason = |result: Result<(), StoreError>| match result {
        Err(StoreError::Invalid { reason, .. }) => reason,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        reason(store.delete_category(transport, None)),
        "it has subcategories; move or delete those first"
    );
    assert_eq!(
        reason(store.delete_category(food, None)),
        "it has a budget; remove the budget first"
    );
    let eating = named(&store, "Eating out");
    assert_eq!(
        reason(store.delete_category(eating, Some(eating))),
        "it is the category being deleted"
    );
    assert_eq!(
        reason(store.delete_category(eating, Some(salary))),
        "it is an income category and this one is expense"
    );
    assert!(matches!(
        store.delete_category(eating, Some(CategoryId::from(Uuid::now_v7()))),
        Err(StoreError::NotFound { .. })
    ));
}

// ---- Sorting ----

#[test]
fn filing_a_group_files_every_row_and_learns_the_payee() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let account = store.create_account(&wallet(10_000)).unwrap();
    let rides: Vec<_> = (0..3)
        .map(|_| {
            store
                .record_transaction(&NewTransaction {
                    counterparty: Some("Bolt".to_owned()),
                    ..spend(account.id, 900)
                })
                .unwrap()
                .id
        })
        .collect();
    assert_eq!(store.uncategorised().unwrap().len(), 3);

    let changed = store
        .file_many(
            &rides,
            Some(transport),
            Some(&Lesson {
                matched_field: MatchedField::Counterparty,
                pattern: " Bolt ".to_owned(),
            }),
        )
        .unwrap();

    assert_eq!(changed, 3);
    assert!(store.uncategorised().unwrap().is_empty());
    let suggested = store
        .suggest_category("Ride home", Some("BOLT"), Direction::Out)
        .unwrap();
    assert_eq!(suggested.verdict.category_id, Some(transport));
    assert!(matches!(
        suggested.verdict.basis,
        mt_core::categorise::Basis::Rule(_)
    ));
}

#[test]
fn learning_the_same_payee_again_re_points_the_rule_rather_than_adding_one() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let eating = named(&store, "Eating out");
    let account = store.create_account(&wallet(10_000)).unwrap();
    let first = store
        .record_transaction(&NewTransaction {
            counterparty: Some("Bolt".to_owned()),
            ..spend(account.id, 900)
        })
        .unwrap();
    let second = store
        .record_transaction(&NewTransaction {
            counterparty: Some("Bolt".to_owned()),
            ..spend(account.id, 1_200)
        })
        .unwrap();
    let lesson = Lesson {
        matched_field: MatchedField::Counterparty,
        pattern: "Bolt".to_owned(),
    };

    store
        .file_many(&[first.id], Some(transport), Some(&lesson))
        .unwrap();
    store
        .file_many(
            &[second.id],
            Some(eating),
            Some(&Lesson {
                pattern: "bolt".to_owned(),
                ..lesson.clone()
            }),
        )
        .unwrap();

    let suggested = store
        .suggest_category("x", Some("Bolt"), Direction::Out)
        .unwrap();
    assert_eq!(suggested.verdict.category_id, Some(eating));
    assert!(suggested.skipped_rules.is_empty());
}

#[test]
fn a_filing_with_any_bad_row_or_lesson_files_nothing() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let salary = named(&store, "Salary");
    let account = store.create_account(&wallet(10_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 900)).unwrap();
    let lesson = Lesson {
        matched_field: MatchedField::Counterparty,
        pattern: "Bolt".to_owned(),
    };

    assert!(matches!(
        store.file_many(&[], Some(transport), None),
        Err(StoreError::Invalid { .. })
    ));
    assert!(matches!(
        store.file_many(&[row.id, row.id], Some(transport), None),
        Err(StoreError::Invalid { .. })
    ));
    assert!(matches!(
        store.file_many(&[row.id], None, Some(&lesson)),
        Err(StoreError::Invalid { .. })
    ));
    assert!(matches!(
        store.file_many(&[row.id], Some(salary), None),
        Err(StoreError::Invalid {
            entity: "category",
            ..
        })
    ));
    let blank = Lesson {
        pattern: "   ".to_owned(),
        ..lesson.clone()
    };
    assert!(matches!(
        store.file_many(&[row.id], Some(transport), Some(&blank)),
        Err(StoreError::Invalid { .. })
    ));
    let raw = Lesson {
        matched_field: MatchedField::RawText,
        ..lesson
    };
    assert!(matches!(
        store.file_many(&[row.id], Some(transport), Some(&raw)),
        Err(StoreError::Invalid { .. })
    ));

    let leg = store.record_transaction(&spend(account.id, 300)).unwrap();
    let store = change_directly(
        store,
        &directory,
        &format!(
            "UPDATE transactions SET transfer_id = '{}' WHERE id = '{}';",
            Uuid::now_v7(),
            leg.id
        ),
    );
    assert!(matches!(
        store.file_many(&[row.id, leg.id], Some(transport), None),
        Err(StoreError::Invalid { .. })
    ));
    assert!(
        store
            .transactions_for_account(account.id)
            .unwrap()
            .iter()
            .all(|each| each.category_id.is_none())
    );
    assert_eq!(
        store.uncategorised().unwrap().len(),
        1,
        "the transfer leg is not waiting to be sorted"
    );
}

/// An inbox line filed under `category`, written directly: the device has no inbox repo yet.
fn inbox_line(
    id: &str,
    category: CategoryId,
    status: &str,
    transaction_id: Option<&str>,
) -> String {
    format!(
        "INSERT INTO inbox_items (id, source, received_at, fingerprint, direction, amount_minor, currency,
             booked_at, label, category_id, status, transaction_id, created_at, updated_at, device_id)
         VALUES ('{id}', 'sms', 0, 'fp-{id}', 'out', 500, 'GHS', 0, 'Ride', '{category}', '{status}', {},
             0, 0, '00000000-0000-0000-0000-000000000001');",
        transaction_id.map_or("NULL".to_owned(), |tx| format!("'{tx}'"))
    )
}

fn inbox_category(directory: &tempfile::TempDir, id: &str) -> Option<String> {
    common::raw_connection(directory)
        .query_row(
            "SELECT category_id FROM inbox_items WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn deleting_a_category_moves_its_series_and_pending_inbox_lines_but_not_settled_ones() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let other = named(&store, "Other spending");
    let account = store.create_account(&wallet(0)).unwrap();
    let row = store.record_transaction(&spend(account.id, 500)).unwrap();
    let series = store
        .create_recurring(
            &mt_store::NewRecurring {
                account_id: account.id,
                direction: Direction::Out,
                amount: cedis(1_000),
                category_id: Some(transport),
                label: "Fare".to_owned(),
                counterparty: None,
                freq: mt_core::enums::RecurrenceFreq::Monthly,
                interval: 1,
                starts_on: date!(2026 - 12 - 01),
                ends_on: None,
                timezone: "Africa/Accra".to_owned(),
            },
            date!(2026 - 11 - 15),
        )
        .unwrap();
    let pending = "11111111-1111-7111-8111-111111111111";
    let accepted = "22222222-2222-7222-8222-222222222222";
    let store = change_directly(
        store,
        &directory,
        &(inbox_line(pending, transport, "pending", None)
            + &inbox_line(accepted, transport, "accepted", Some(&row.id.to_string()))),
    );

    store.delete_category(transport, Some(other)).unwrap();

    assert_eq!(store.recurring_rules().unwrap()[0].category_id, Some(other));
    assert!(
        store
            .transactions_for_account(account.id)
            .unwrap()
            .iter()
            .filter(|each| each.recurring_id == Some(series.id))
            .all(|each| each.category_id == Some(other))
    );
    drop(store);
    assert_eq!(inbox_category(&directory, pending), Some(other.to_string()));
    assert_eq!(
        inbox_category(&directory, accepted),
        Some(transport.to_string()),
        "a settled line keeps what it was"
    );
}

#[test]
fn deleting_a_category_with_no_target_leaves_its_series_and_pending_lines_unfiled() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let account = store.create_account(&wallet(0)).unwrap();
    store
        .create_recurring(
            &mt_store::NewRecurring {
                account_id: account.id,
                direction: Direction::Out,
                amount: cedis(1_000),
                category_id: Some(transport),
                label: "Fare".to_owned(),
                counterparty: None,
                freq: mt_core::enums::RecurrenceFreq::Monthly,
                interval: 1,
                starts_on: date!(2026 - 12 - 01),
                ends_on: None,
                timezone: "Africa/Accra".to_owned(),
            },
            date!(2026 - 11 - 15),
        )
        .unwrap();
    let pending = "33333333-3333-7333-8333-333333333333";
    let store = change_directly(
        store,
        &directory,
        &inbox_line(pending, transport, "pending", None),
    );

    store.delete_category(transport, None).unwrap();

    assert_eq!(store.recurring_rules().unwrap()[0].category_id, None);
    drop(store);
    assert_eq!(inbox_category(&directory, pending), None);
}

#[test]
fn one_leg_of_a_transfer_is_not_deleted_alone() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let leg = store.record_transaction(&spend(account.id, 500)).unwrap();
    let store = change_directly(
        store,
        &directory,
        &format!(
            "UPDATE transactions SET transfer_id = '{}' WHERE id = '{}';",
            Uuid::now_v7(),
            leg.id
        ),
    );

    assert!(matches!(
        store.delete_transaction(leg.id),
        Err(StoreError::Invalid { .. })
    ));
    assert_eq!(store.transactions_for_account(account.id).unwrap().len(), 1);
}

#[test]
fn a_payee_spelt_in_another_case_is_learned_into_the_same_rule() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let fees = named(&store, "MoMo & bank fees");
    let other = named(&store, "Other spending");
    let account = store.create_account(&wallet(0)).unwrap();
    let first = store
        .record_transaction(&NewTransaction {
            counterparty: Some("ÉCOBANK".to_owned()),
            ..spend(account.id, 100)
        })
        .unwrap();
    let second = store
        .record_transaction(&NewTransaction {
            counterparty: Some("écobank".to_owned()),
            ..spend(account.id, 100)
        })
        .unwrap();

    store
        .file_many(
            &[first.id],
            Some(fees),
            Some(&Lesson {
                matched_field: MatchedField::Counterparty,
                pattern: "ÉCOBANK".to_owned(),
            }),
        )
        .unwrap();
    store
        .file_many(
            &[second.id],
            Some(other),
            Some(&Lesson {
                matched_field: MatchedField::Counterparty,
                pattern: "écobank".to_owned(),
            }),
        )
        .unwrap();

    let suggested = store
        .suggest_category("Charge", Some("Écobank"), Direction::Out)
        .unwrap();
    assert_eq!(
        suggested.verdict.category_id,
        Some(other),
        "the correction won"
    );
}

#[test]
fn learning_re_points_every_rule_already_on_that_payee() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let other = named(&store, "Other spending");
    let account = store.create_account(&wallet(0)).unwrap();
    let ride = store
        .record_transaction(&NewTransaction {
            counterparty: Some("Bolt".to_owned()),
            ..spend(account.id, 900)
        })
        .unwrap();
    // Two rules on the same payee, as two devices learning at once would leave after sync.
    let store = change_directly(
        store,
        &directory,
        &["44444444-4444-7444-8444-444444444444", "55555555-5555-7555-8555-555555555555"]
            .map(|id| format!(
                "INSERT INTO category_rules (id, pattern, matched_field, category_id, created_at, updated_at, device_id)
                 VALUES ('{id}', 'Bolt', 'counterparty', '{transport}', 0, 0, '00000000-0000-0000-0000-000000000001');"
            ))
            .join(""),
    );

    store
        .file_many(
            &[ride.id],
            Some(other),
            Some(&Lesson {
                matched_field: MatchedField::Counterparty,
                pattern: "bolt".to_owned(),
            }),
        )
        .unwrap();

    drop(store);
    let pointing: i64 = common::raw_connection(&directory)
        .query_row(&format!("SELECT count(*) FROM category_rules WHERE deleted_at IS NULL AND category_id = '{other}'"), [], |row| row.get(0))
        .unwrap();
    let rules: i64 = common::raw_connection(&directory)
        .query_row(
            "SELECT count(*) FROM category_rules WHERE deleted_at IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        (pointing, rules),
        (2, 2),
        "both moved, and no third was added"
    );
}
