//! Categories on the device: the starting set, the list, and filing a row.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::sync::{Arc, Mutex};

use common::{FixedClock, NOW, change_directly, key, spend, store, wallet};
use mt_core::enums::{CategoryKind, Direction};
use mt_core::ids::{CategoryId, NO_DEVICE, TxId};
use mt_core::starters;
use mt_store::{Change, ChangeObserver, Store, StoreError, Table};
use tempfile::TempDir;
use time::Duration;
use uuid::Uuid;

#[test]
fn a_new_ledger_is_seeded_with_the_starters_in_their_order() {
    let (store, _directory) = store();

    assert!(store.seed_categories().unwrap());
    let categories = store.categories().unwrap();

    let seeded: Vec<(CategoryId, CategoryKind, &str)> = categories
        .iter()
        .map(|category| (category.id, category.kind, category.name.as_str()))
        .collect();
    let expected: Vec<(CategoryId, CategoryKind, &str)> = starters::CATEGORIES
        .iter()
        .map(|starter| {
            (
                starters::starter_id(starter.key),
                starter.kind,
                starter.name,
            )
        })
        .collect();
    assert_eq!(seeded, expected);
    assert!(
        categories
            .iter()
            .all(|category| category.parent_id.is_none())
    );
    assert!(categories.iter().all(|category| !category.is_system));
    // Written as every device writes them: stamped early, by no device, and not to be sent.
    assert!(categories.iter().all(|category| {
        category.sync.created_at == starters::SEEDED_AT
            && category.sync.updated_at == starters::SEEDED_AT
            && category.sync.device_id == NO_DEVICE
    }));
    assert!(store.unsent(usize::MAX).unwrap().is_empty());
}

#[test]
fn seeding_twice_does_not_double_the_list() {
    let (store, _directory) = store();

    assert!(store.seed_categories().unwrap());
    assert!(!store.seed_categories().unwrap());

    assert_eq!(
        store.categories().unwrap().len(),
        starters::CATEGORIES.len()
    );
}

#[derive(Default)]
struct Recorder(Mutex<Vec<Vec<Table>>>);

impl ChangeObserver for Recorder {
    fn changed(&self, change: &Change) {
        self.0.lock().unwrap().push(change.tables.clone());
    }
}

#[test]
fn seeding_tells_listeners_once_and_a_second_seed_not_at_all() {
    let (store, _directory) = store();
    let recorder = Arc::new(Recorder::default());
    store.subscribe(recorder.clone()).unwrap();

    store.seed_categories().unwrap();
    store.seed_categories().unwrap();

    assert_eq!(*recorder.0.lock().unwrap(), vec![vec![Table::Categories]]);
}

#[test]
fn a_row_can_be_recorded_under_a_category() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let transport = store.categories().unwrap()[2].id;
    let account = store.create_account(&wallet(1_000)).unwrap();

    let written = store
        .record_transaction(&mt_store::NewTransaction {
            category_id: Some(transport),
            ..spend(account.id, 500)
        })
        .unwrap();

    assert_eq!(written.category_id, Some(transport));
    assert_eq!(
        store.transactions_for_account(account.id).unwrap()[0].category_id,
        Some(transport)
    );
}

#[test]
fn a_row_under_a_category_that_does_not_exist_is_refused() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(1_000)).unwrap();
    let nowhere = CategoryId::from(Uuid::now_v7());

    let refused = store.record_transaction(&mt_store::NewTransaction {
        category_id: Some(nowhere),
        ..spend(account.id, 500)
    });

    assert!(
        matches!(
            refused,
            Err(StoreError::NotFound {
                entity: "category",
                ..
            })
        ),
        "{refused:?}"
    );
    assert!(
        store
            .transactions_for_account(account.id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_row_can_be_refiled_and_unfiled() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let categories = store.categories().unwrap();
    let account = store.create_account(&wallet(1_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 500)).unwrap();

    let filed = store.set_category(row.id, Some(categories[0].id)).unwrap();
    assert_eq!(filed.category_id, Some(categories[0].id));
    assert_eq!(
        filed.amount, row.amount,
        "refiling changed something besides the category"
    );
    assert_eq!(filed.label, row.label);

    let unfiled = store.set_category(row.id, None).unwrap();
    assert_eq!(unfiled.category_id, None);
}

#[test]
fn refiling_a_row_that_does_not_exist_names_it() {
    let (store, _directory) = store();
    let missing = TxId::from(Uuid::now_v7());

    let refused = store.set_category(missing, None);

    assert!(
        matches!(&refused, Err(StoreError::NotFound { entity: "transaction", id }) if *id == missing.to_string()),
        "{refused:?}"
    );
}

#[test]
fn refiling_under_a_category_that_does_not_exist_leaves_the_row_alone() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let food = store.categories().unwrap()[0].id;
    let account = store.create_account(&wallet(1_000)).unwrap();
    let row = store
        .record_transaction(&mt_store::NewTransaction {
            category_id: Some(food),
            ..spend(account.id, 500)
        })
        .unwrap();

    let refused = store.set_category(row.id, Some(CategoryId::from(Uuid::now_v7())));

    assert!(matches!(
        refused,
        Err(StoreError::NotFound {
            entity: "category",
            ..
        })
    ));
    assert_eq!(
        store.transactions_for_account(account.id).unwrap()[0].category_id,
        Some(food)
    );
}

#[test]
fn refiling_stamps_the_row_and_never_backwards_in_time() {
    let clock = FixedClock::at(NOW);
    let directory = TempDir::new().unwrap();
    let store =
        Store::open_with(&directory.path().join("ledger.db"), &key(), clock.clone()).unwrap();
    store.seed_categories().unwrap();
    let food = store.categories().unwrap()[0].id;
    let account = store.create_account(&wallet(1_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 500)).unwrap();

    clock.advance(Duration::minutes(5));
    let later = store.set_category(row.id, Some(food)).unwrap();
    assert_eq!(later.sync.updated_at, NOW + Duration::minutes(5));
    assert_eq!(later.sync.created_at, row.sync.created_at);

    // The handset's clock steps back an hour, as a phone's does when it finds the network.
    clock.advance(Duration::hours(-1));
    // Still a millisecond on: the same stamp would read to the sync as the same write.
    let stepped_back = store.set_category(row.id, None).unwrap();
    assert_eq!(
        stepped_back.sync.updated_at,
        later.sync.updated_at + Duration::milliseconds(1)
    );
}

fn named(store: &Store, name: &str) -> CategoryId {
    store
        .categories()
        .unwrap()
        .into_iter()
        .find(|category| category.name == name)
        .unwrap_or_else(|| panic!("no starter called {name}"))
        .id
}

#[test]
fn money_in_is_refused_a_spending_category() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let rent = named(&store, "Rent & housing");
    let account = store.create_account(&wallet(1_000)).unwrap();

    let refused = store.record_transaction(&mt_store::NewTransaction {
        direction: Direction::In,
        category_id: Some(rent),
        ..spend(account.id, 500)
    });

    match &refused {
        Err(StoreError::Invalid {
            entity: "category",
            reason,
        }) => assert_eq!(
            reason,
            "“Rent & housing” is for money out, and this row is money in"
        ),
        other => panic!("{other:?}"),
    }
    assert!(
        store
            .transactions_for_account(account.id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_row_is_not_refiled_under_the_other_kind() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let salary = named(&store, "Salary");
    let account = store.create_account(&wallet(1_000)).unwrap();
    let row = store
        .record_transaction(&mt_store::NewTransaction {
            category_id: Some(transport),
            ..spend(account.id, 500)
        })
        .unwrap();

    let refused = store.set_category(row.id, Some(salary));

    assert!(
        matches!(
            &refused,
            Err(StoreError::Invalid {
                entity: "category",
                ..
            })
        ),
        "{refused:?}"
    );
    assert_eq!(
        store.transactions_for_account(account.id).unwrap()[0].category_id,
        Some(transport)
    );
}

#[test]
fn refiling_marks_the_row_as_last_changed_here() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let account = store.create_account(&wallet(1_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 500)).unwrap();
    // As if the row had come from the web: another device wrote it last.
    let elsewhere = "00000000-0000-0000-0000-0000000000aa";
    let store = change_directly(
        store,
        &directory,
        &format!(
            "UPDATE transactions SET device_id = '{elsewhere}' WHERE id = '{}';",
            row.id
        ),
    );
    assert_eq!(
        store.transactions_for_account(account.id).unwrap()[0]
            .sync
            .device_id
            .to_string(),
        elsewhere
    );

    let filed = store.set_category(row.id, Some(transport)).unwrap();

    assert_eq!(filed.sync.device_id, store.device_id());
}

#[test]
fn a_transfer_leg_is_refused_a_category() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let account = store.create_account(&wallet(1_000)).unwrap();
    let row = store.record_transaction(&spend(account.id, 500)).unwrap();
    // The device cannot make a transfer yet; mark the row as one leg of a pair directly.
    let store = change_directly(
        store,
        &directory,
        &format!(
            "UPDATE transactions SET transfer_id = '{}' WHERE id = '{}';",
            Uuid::now_v7(),
            row.id
        ),
    );

    let refused = store.set_category(row.id, Some(transport));

    match &refused {
        Err(StoreError::Invalid { reason, .. }) => assert_eq!(
            reason,
            "a transfer between your own accounts is not filed under a category"
        ),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        store.transactions_for_account(account.id).unwrap()[0].category_id,
        None
    );
}

#[test]
fn a_snapshot_holds_the_accounts_rows_and_categories_together() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let account = store.create_account(&wallet(1_000)).unwrap();
    let row = store
        .record_transaction(&mt_store::NewTransaction {
            category_id: Some(transport),
            ..spend(account.id, 500)
        })
        .unwrap();

    let snapshot = store.snapshot().unwrap();

    assert_eq!(snapshot.accounts, store.accounts().unwrap());
    assert_eq!(snapshot.transactions, vec![row]);
    assert_eq!(snapshot.categories, store.categories().unwrap());
}
