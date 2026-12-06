//! Changing a row after it was written: what may change, what is refused, and what follows.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::sync::{Arc, Mutex};

use common::{NOW, cedis, spend, store, wallet};
use mt_core::enums::{Direction, RecurrenceFreq, TxStatus};
use mt_core::ids::{CategoryId, TxId};
use mt_core::ledger::BalanceBasis;
use mt_core::model::Transaction;
use mt_core::money::{Currency, Money};
use mt_store::{
    Change, ChangeObserver, NewRecurring, NewTransaction, NewTransfer, Store, StoreError, Table,
    TransactionEdit,
};
use time::Duration;
use time::macros::date;
use uuid::Uuid;

/// The edit that leaves `row` as it is, for a test to change one field of.
fn unchanged(row: &Transaction) -> TransactionEdit {
    TransactionEdit {
        direction: row.direction,
        amount: row.amount,
        booked_at: row.booked_at,
        category_id: row.category_id,
        label: row.label.clone(),
        counterparty: row.counterparty.clone(),
        note: row.note.clone(),
        status: row.status,
        expected_updated_at: Some(row.sync.updated_at),
    }
}

fn rent_series(account_id: mt_core::ids::AccountId) -> NewRecurring {
    NewRecurring {
        account_id,
        direction: Direction::Out,
        amount: cedis(150_000),
        category_id: None,
        label: "Rent".to_owned(),
        counterparty: None,
        freq: RecurrenceFreq::Monthly,
        interval: 1,
        starts_on: date!(2026 - 12 - 01),
        ends_on: None,
        timezone: "Africa/Accra".to_owned(),
    }
}

fn named(store: &Store, name: &str) -> CategoryId {
    store
        .categories()
        .unwrap()
        .into_iter()
        .find(|category| category.name == name)
        .unwrap()
        .id
}

#[derive(Debug, Default)]
struct Recorder(Mutex<Vec<Change>>);

impl ChangeObserver for Recorder {
    fn changed(&self, change: &Change) {
        self.0.lock().unwrap().push(change.clone());
    }
}

#[test]
fn an_edit_changes_every_field_it_names_and_keeps_the_row() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let account = store.create_account(&wallet(50_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 1_000)).unwrap();
    let food = named(&store, "Eating out");

    let edited = store
        .edit_transaction(
            row.id,
            &TransactionEdit {
                amount: cedis(2_500),
                booked_at: NOW - Duration::days(2),
                category_id: Some(food),
                label: "Waakye".to_owned(),
                counterparty: Some("Auntie Muni".to_owned()),
                note: Some("lunch".to_owned()),
                ..unchanged(&row)
            },
        )
        .unwrap();

    assert_eq!(edited.id, row.id);
    assert_eq!(edited.account_id, account.id);
    assert_eq!(edited.amount, cedis(2_500));
    assert_eq!(edited.booked_at, NOW - Duration::days(2));
    assert_eq!(edited.category_id, Some(food));
    assert_eq!(edited.label, "Waakye");
    assert_eq!(edited.counterparty.as_deref(), Some("Auntie Muni"));
    assert_eq!(edited.note.as_deref(), Some("lunch"));
    assert_eq!(edited.source, row.source);
    assert_eq!(
        store.transactions_for_account(account.id).unwrap(),
        vec![edited]
    );
    assert_eq!(
        store
            .account_balance(account.id, BalanceBasis::Confirmed)
            .unwrap(),
        cedis(47_500)
    );
}

#[test]
fn an_edit_can_turn_money_out_into_money_in() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 1_000)).unwrap();

    store
        .edit_transaction(
            row.id,
            &TransactionEdit {
                direction: Direction::In,
                ..unchanged(&row)
            },
        )
        .unwrap();

    assert_eq!(
        store
            .account_balance(account.id, BalanceBasis::Confirmed)
            .unwrap(),
        cedis(11_000)
    );
}

#[test]
fn an_edit_is_announced_and_marked_to_send() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 1_000)).unwrap();
    let recorder = Arc::new(Recorder::default());
    let observer: Arc<dyn ChangeObserver> = recorder.clone();
    store.subscribe(observer).unwrap();

    let edited = store
        .edit_transaction(
            row.id,
            &TransactionEdit {
                label: "Taxi".to_owned(),
                ..unchanged(&row)
            },
        )
        .unwrap();

    let changes = recorder.0.lock().unwrap().clone();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].tables, vec![Table::Transactions]);
    assert!(edited.sync.updated_at > row.sync.updated_at);
    assert!(
        store
            .unsent(usize::MAX)
            .unwrap()
            .iter()
            .any(|sent| sent.id() == *row.id.as_uuid())
    );
}

#[test]
fn one_side_of_a_move_is_refused() {
    let (store, _directory) = store();
    let momo = store.create_account(&wallet(100_000)).unwrap();
    let bank = store.create_account(&wallet(0)).unwrap();
    let [out, _into] = store
        .record_transfer(&NewTransfer {
            from: momo.id,
            to: bank.id,
            amount: cedis(50_000),
            booked_at: NOW,
            label: "MoMo to GCB".to_owned(),
            note: None,
            status: TxStatus::Confirmed,
        })
        .unwrap();

    let refused = store.edit_transaction(
        out.id,
        &TransactionEdit {
            amount: cedis(1),
            ..unchanged(&out)
        },
    );

    assert!(matches!(refused, Err(StoreError::Invalid { .. })));
    assert_eq!(store.transactions_for_account(momo.id).unwrap(), vec![out]);
}

#[test]
fn a_balance_correction_is_refused() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let adjustment = store
        .reconcile(account.id, cedis(9_000), NOW)
        .unwrap()
        .adjustment
        .unwrap();

    let refused = store.edit_transaction(
        adjustment.id,
        &TransactionEdit {
            amount: cedis(5),
            ..unchanged(&adjustment)
        },
    );

    assert!(matches!(refused, Err(StoreError::Invalid { .. })));
}

#[test]
fn a_category_of_the_other_kind_is_refused() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 1_000)).unwrap();
    let salary = named(&store, "Salary");

    let refused = store.edit_transaction(
        row.id,
        &TransactionEdit {
            category_id: Some(salary),
            ..unchanged(&row)
        },
    );

    assert!(matches!(refused, Err(StoreError::Invalid { .. })));
    assert_eq!(
        store.transactions_for_account(account.id).unwrap(),
        vec![row]
    );
}

#[test]
fn a_category_that_is_not_there_is_not_found() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 1_000)).unwrap();

    let refused = store.edit_transaction(
        row.id,
        &TransactionEdit {
            category_id: Some(CategoryId::from(Uuid::now_v7())),
            ..unchanged(&row)
        },
    );

    assert!(matches!(refused, Err(StoreError::NotFound { .. })));
}

#[test]
fn an_edit_over_a_row_that_changed_since_it_was_opened_is_refused() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let opened = store.record_transaction(&spend(account.id, 1_000)).unwrap();
    // Meanwhile, another screen (or sync) files it.
    let filed = store
        .set_category(opened.id, Some(named(&store, "Transport")))
        .unwrap();

    let stale = store.edit_transaction(
        opened.id,
        &TransactionEdit {
            label: "Taxi".to_owned(),
            ..unchanged(&opened)
        },
    );

    match stale {
        Err(StoreError::Conflict { reason, .. }) => {
            assert_eq!(reason, "this entry changed since you opened it");
        }
        other => panic!("expected a conflict, got {other:?}"),
    }
    assert_eq!(store.transaction(opened.id).unwrap(), filed);
}

#[test]
fn an_edit_with_no_version_writes_regardless() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let opened = store.record_transaction(&spend(account.id, 1_000)).unwrap();
    store
        .set_category(opened.id, Some(named(&store, "Transport")))
        .unwrap();

    let written = store
        .edit_transaction(
            opened.id,
            &TransactionEdit {
                label: "Taxi".to_owned(),
                expected_updated_at: None,
                ..unchanged(&opened)
            },
        )
        .unwrap();

    assert_eq!(written.label, "Taxi");
}

#[test]
fn a_planned_row_settles_by_edit_and_a_settled_one_can_be_planned_again() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let planned = store
        .record_transaction(&NewTransaction {
            status: TxStatus::Pending,
            booked_at: NOW - Duration::days(1),
            ..spend(account.id, 1_000)
        })
        .unwrap();
    let confirmed = |store: &Store| {
        store
            .account_balance(account.id, BalanceBasis::Confirmed)
            .unwrap()
    };
    assert_eq!(confirmed(&store), cedis(10_000));

    let settled = store
        .edit_transaction(
            planned.id,
            &TransactionEdit {
                status: TxStatus::Confirmed,
                ..unchanged(&planned)
            },
        )
        .unwrap();
    assert_eq!(confirmed(&store), cedis(9_000));

    store
        .edit_transaction(
            planned.id,
            &TransactionEdit {
                status: TxStatus::Pending,
                ..unchanged(&settled)
            },
        )
        .unwrap();
    assert_eq!(confirmed(&store), cedis(10_000));
}

#[test]
fn one_row_reads_by_id_and_a_deleted_one_is_not_found() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 1_000)).unwrap();

    assert_eq!(store.transaction(row.id).unwrap(), row);
    store.delete_transaction(row.id).unwrap();
    assert!(matches!(
        store.transaction(row.id),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn an_amount_in_another_currency_is_refused() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 1_000)).unwrap();

    let refused = store.edit_transaction(
        row.id,
        &TransactionEdit {
            amount: Money::new(1_000, Currency::parse("USD").unwrap()),
            ..unchanged(&row)
        },
    );

    assert!(matches!(refused, Err(StoreError::Invalid { .. })));
}

#[test]
fn an_empty_label_and_a_negative_amount_are_refused() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 1_000)).unwrap();

    let blank = store.edit_transaction(
        row.id,
        &TransactionEdit {
            label: "   ".to_owned(),
            ..unchanged(&row)
        },
    );
    let negative = store.edit_transaction(
        row.id,
        &TransactionEdit {
            amount: cedis(-1),
            ..unchanged(&row)
        },
    );

    assert!(matches!(blank, Err(StoreError::Invalid { .. })));
    assert!(matches!(negative, Err(StoreError::Invalid { .. })));
}

#[test]
fn a_row_that_is_not_there_is_not_found() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(10_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 1_000)).unwrap();
    store.delete_transaction(row.id).unwrap();

    let gone = store.edit_transaction(row.id, &unchanged(&row));
    let never = store.edit_transaction(TxId::from(Uuid::now_v7()), &unchanged(&row));

    assert!(matches!(gone, Err(StoreError::NotFound { .. })));
    assert!(matches!(never, Err(StoreError::NotFound { .. })));
}

#[test]
fn a_planned_payment_moves_but_not_onto_another_of_its_series() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(500_000)).unwrap();
    store
        .create_recurring(&rent_series(account.id), date!(2026 - 11 - 15))
        .unwrap();
    let planned = store.transactions_for_account(account.id).unwrap();
    let (first, second) = (&planned[0], &planned[1]);

    let moved = store
        .edit_transaction(
            first.id,
            &TransactionEdit {
                booked_at: first.booked_at + Duration::days(3),
                amount: cedis(160_000),
                ..unchanged(first)
            },
        )
        .unwrap();
    let clash = store.edit_transaction(
        first.id,
        &TransactionEdit {
            booked_at: second.booked_at,
            ..unchanged(&moved)
        },
    );

    assert_eq!(moved.recurring_id, first.recurring_id);
    assert_eq!(moved.amount, cedis(160_000));
    assert!(matches!(clash, Err(StoreError::Invalid { .. })));
}

#[test]
fn a_payment_can_take_the_moment_of_one_that_was_deleted() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(500_000)).unwrap();
    store
        .create_recurring(&rent_series(account.id), date!(2026 - 11 - 15))
        .unwrap();
    let planned = store.transactions_for_account(account.id).unwrap();
    let (first, second) = (&planned[0], &planned[1]);
    store.delete_transaction(first.id).unwrap();

    let moved = store
        .edit_transaction(
            second.id,
            &TransactionEdit {
                booked_at: first.booked_at,
                ..unchanged(second)
            },
        )
        .unwrap();

    assert_eq!(moved.booked_at, first.booked_at);
}

#[test]
fn a_row_moved_from_after_a_count_to_before_it_keeps_the_count_true() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(60_000)).unwrap();
    store.reconcile(account.id, cedis(50_000), NOW).unwrap();
    let later = store
        .record_transaction(&NewTransaction {
            booked_at: NOW + Duration::hours(1),
            ..spend(account.id, 12_000)
        })
        .unwrap();
    assert_eq!(
        store
            .account_balance(account.id, BalanceBasis::Confirmed)
            .unwrap(),
        cedis(38_000)
    );

    store
        .edit_transaction(
            later.id,
            &TransactionEdit {
                booked_at: NOW - Duration::days(1),
                ..unchanged(&later)
            },
        )
        .unwrap();

    // The count said 500.00 at its moment. With the spend now before it, the correction
    // shrinks from 100.00 out to 20.00 in, and the balance is what was counted.
    assert_eq!(
        store
            .account_balance(account.id, BalanceBasis::Confirmed)
            .unwrap(),
        cedis(50_000)
    );
}

#[test]
fn an_edit_before_a_count_keeps_the_count_true() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(50_000)).unwrap();
    let row = store
        .record_transaction(&NewTransaction {
            booked_at: NOW - Duration::days(1),
            ..spend(account.id, 12_000)
        })
        .unwrap();
    store.reconcile(account.id, cedis(34_000), NOW).unwrap();

    store
        .edit_transaction(
            row.id,
            &TransactionEdit {
                amount: cedis(15_000),
                ..unchanged(&row)
            },
        )
        .unwrap();

    // The count said 340.00 at that moment; the correction shrinks to keep it so.
    assert_eq!(
        store
            .account_balance(account.id, BalanceBasis::Confirmed)
            .unwrap(),
        cedis(34_000)
    );
}
