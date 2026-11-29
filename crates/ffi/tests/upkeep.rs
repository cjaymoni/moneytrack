//! Counting, the category list and sorting, through the calls an app makes.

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
use mt_ffi::enums::{CategoryKind, Direction, MatchedField, TxSource};
use mt_ffi::store::{Store, StoreError, open_store};
use mt_ffi::upkeep::{LessonDto, NewCategoryDto};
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

#[tokio::test]
async fn a_count_writes_one_adjustment_and_undo_removes_it() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(38_000)).await.unwrap();

    let found = store
        .reconcile(
            account.id.clone(),
            money(34_000),
            "2026-11-10T09:00:00Z".to_owned(),
        )
        .await
        .unwrap();

    assert_eq!(found.ledger, money(38_000));
    let adjustment = found.adjustment.unwrap();
    assert_eq!(adjustment.label, "Balance updated to 340.00 GHS");
    assert_eq!(adjustment.direction, Direction::Out);
    assert_eq!(adjustment.source, TxSource::Adjustment);
    store.delete_transaction(adjustment.id).await.unwrap();
    assert!(
        store
            .transactions_for_account(account.id.clone())
            .await
            .unwrap()
            .is_empty()
    );

    let agreed = store
        .reconcile(account.id, money(38_000), "2026-11-10T09:00:00Z".to_owned())
        .await
        .unwrap();
    assert_eq!(agreed.adjustment, None);
}

#[tokio::test]
async fn a_category_is_added_renamed_and_deleted() {
    let (store, _directory) = store().await;
    let transport = store
        .categories()
        .await
        .unwrap()
        .into_iter()
        .find(|category| category.name == "Transport")
        .unwrap();

    let trotro = store
        .create_category(NewCategoryDto {
            name: "Trotro".to_owned(),
            kind: CategoryKind::Expense,
            parent_id: Some(transport.id.clone()),
        })
        .await
        .unwrap();
    assert_eq!(trotro.parent_id.as_deref(), Some(transport.id.as_str()));
    let renamed = store
        .rename_category(trotro.id.clone(), "Tro-tro".to_owned())
        .await
        .unwrap();
    assert_eq!(renamed.name, "Tro-tro");

    let refused = store.delete_category(transport.id.clone(), None).await;
    assert!(
        matches!(refused, Err(StoreError::Invalid { .. })),
        "{refused:?}"
    );
    store
        .delete_category(trotro.id, Some(transport.id))
        .await
        .unwrap();
}

#[tokio::test]
async fn sorting_files_a_group_and_the_rule_suggests_next_time() {
    let (store, _directory) = store().await;
    let transport = store
        .categories()
        .await
        .unwrap()
        .into_iter()
        .find(|category| category.name == "Transport")
        .unwrap();
    let account = store.create_account(account_input(0)).await.unwrap();
    let mut ride = transaction_input(&account.id, 900);
    ride.counterparty = Some("Bolt".to_owned());
    let ride = store.record_transaction(ride).await.unwrap();
    assert_eq!(store.uncategorised().await.unwrap().len(), 1);

    let changed = store
        .file_many(
            vec![ride.id],
            Some(transport.id.clone()),
            Some(LessonDto {
                matched_field: MatchedField::Counterparty,
                pattern: "Bolt".to_owned(),
            }),
        )
        .await
        .unwrap();

    assert_eq!(changed, 1);
    assert!(store.uncategorised().await.unwrap().is_empty());
    let suggested = store
        .suggest_category("Ride".to_owned(), Some("Bolt".to_owned()), Direction::Out)
        .await
        .unwrap();
    assert_eq!(
        suggested.category_id.as_deref(),
        Some(transport.id.as_str())
    );
}
