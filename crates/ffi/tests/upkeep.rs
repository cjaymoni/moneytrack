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

fn edit_of(row: &mt_ffi::dto::TransactionDto) -> mt_ffi::store::TransactionEditDto {
    mt_ffi::store::TransactionEditDto {
        direction: row.direction,
        amount: row.amount.clone(),
        booked_at: row.booked_at.clone(),
        category_id: row.category_id.clone(),
        label: row.label.clone(),
        counterparty: row.counterparty.clone(),
        note: row.note.clone(),
        status: row.status,
        expected_updated_at: Some(row.sync.updated_at.clone()),
    }
}

#[tokio::test]
async fn an_edit_changes_the_row_in_place() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(10_000)).await.unwrap();
    let row = store
        .record_transaction(transaction_input(&account.id, 1_000))
        .await
        .unwrap();

    let edited = store
        .edit_transaction(
            row.id.clone(),
            mt_ffi::store::TransactionEditDto {
                amount: money(2_000),
                label: "Taxi".to_owned(),
                booked_at: "2026-11-14T12:00:00Z".to_owned(),
                ..edit_of(&row)
            },
        )
        .await
        .unwrap();

    assert_eq!(edited.id, row.id);
    assert_eq!(edited.amount, money(2_000));
    assert_eq!(edited.label, "Taxi");
    assert_eq!(edited.booked_at, "2026-11-14T12:00:00Z");
    assert_eq!(
        store.transactions_for_account(account.id).await.unwrap(),
        vec![edited]
    );
}

#[tokio::test]
async fn an_edit_with_a_bad_date_or_a_correction_is_refused() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(10_000)).await.unwrap();
    let row = store
        .record_transaction(transaction_input(&account.id, 1_000))
        .await
        .unwrap();
    let adjustment = store
        .reconcile(
            account.id.clone(),
            money(5_000),
            "2026-11-16T09:00:00Z".to_owned(),
        )
        .await
        .unwrap()
        .adjustment
        .unwrap();

    let bad_date = store
        .edit_transaction(
            row.id.clone(),
            mt_ffi::store::TransactionEditDto {
                booked_at: "yesterday".to_owned(),
                ..edit_of(&row)
            },
        )
        .await;
    let correction = store
        .edit_transaction(adjustment.id.clone(), edit_of(&adjustment))
        .await;

    assert!(matches!(bad_date, Err(StoreError::Value { .. })));
    assert!(matches!(correction, Err(StoreError::Invalid { .. })));
}

#[tokio::test]
async fn an_edit_over_a_changed_row_is_refused_and_one_row_reads_by_id() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(10_000)).await.unwrap();
    let opened = store
        .record_transaction(transaction_input(&account.id, 1_000))
        .await
        .unwrap();
    let meanwhile = store
        .edit_transaction(
            opened.id.clone(),
            mt_ffi::store::TransactionEditDto {
                label: "Taxi".to_owned(),
                ..edit_of(&opened)
            },
        )
        .await
        .unwrap();

    let stale = store
        .edit_transaction(
            opened.id.clone(),
            mt_ffi::store::TransactionEditDto {
                label: "Bus".to_owned(),
                ..edit_of(&opened)
            },
        )
        .await;

    assert!(
        matches!(&stale, Err(StoreError::Conflict { reason, .. }) if reason == "this entry changed since you opened it")
    );
    assert_eq!(
        store.transaction(opened.id.clone()).await.unwrap(),
        meanwhile
    );
    store.delete_transaction(opened.id.clone()).await.unwrap();
    assert!(matches!(
        store.transaction(opened.id).await,
        Err(StoreError::NotFound { .. })
    ));
}
