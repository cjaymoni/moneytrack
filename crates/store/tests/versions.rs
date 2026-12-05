//! Every write of a synced row is stamped strictly after the one before it.
//!
//! The sync settles two copies of a row by `updated_at`, then device id
//! (`mt_sync::version`). Two different writes that carried the same stamp would look like
//! the same write, and the second would be ignored on every other device. So an edit is
//! stamped at least a millisecond after the version it replaces, whatever the clock says.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{FixedClock, NOW, key, ledger_file, spend, wallet};
use mt_core::enums::CategoryKind;
use mt_store::Store;
use tempfile::TempDir;
use time::{Duration, OffsetDateTime};

/// A store whose clock the test holds.
fn store_with_clock() -> (Store, std::sync::Arc<FixedClock>, TempDir) {
    let clock = FixedClock::at(NOW);
    let directory = TempDir::new().unwrap();
    let store = Store::open_with(&ledger_file(&directory), &key(), clock.clone()).unwrap();
    (store, clock, directory)
}

fn stamp_of(store: &Store, id: mt_core::ids::TxId) -> OffsetDateTime {
    store
        .transactions()
        .unwrap()
        .into_iter()
        .find(|row| row.id == id)
        .unwrap()
        .sync
        .updated_at
}

#[test]
fn two_edits_in_the_same_millisecond_get_different_stamps() {
    let (store, _clock, _directory) = store_with_clock();
    store.seed_categories().unwrap();
    let account = store.create_account(&wallet(0)).unwrap();
    let row = store.record_transaction(&spend(account.id, 500)).unwrap();
    let spending: Vec<_> = store
        .categories()
        .unwrap()
        .into_iter()
        .filter(|category| category.kind == CategoryKind::Expense)
        .take(2)
        .collect();

    // The clock does not move between the three writes.
    let first = store.set_category(row.id, Some(spending[0].id)).unwrap();
    let second = store.set_category(row.id, Some(spending[1].id)).unwrap();

    assert!(first.sync.updated_at > row.sync.updated_at);
    assert!(second.sync.updated_at > first.sync.updated_at);
    assert_eq!(
        second.sync.updated_at - first.sync.updated_at,
        Duration::milliseconds(1)
    );
}

#[test]
fn an_edit_after_the_clock_was_stepped_back_is_still_later() {
    let (store, clock, _directory) = store_with_clock();
    store.seed_categories().unwrap();
    let account = store.create_account(&wallet(0)).unwrap();
    let row = store.record_transaction(&spend(account.id, 500)).unwrap();
    let category = store
        .categories()
        .unwrap()
        .into_iter()
        .find(|category| category.kind == CategoryKind::Expense)
        .unwrap();
    clock.advance(Duration::minutes(10));
    let filed = store.set_category(row.id, Some(category.id)).unwrap();

    clock.advance(-Duration::hours(1));
    let unfiled = store.set_category(row.id, None).unwrap();

    assert!(unfiled.sync.updated_at > filed.sync.updated_at);
}

#[test]
fn renames_and_deletes_are_stamped_strictly_later_too() {
    let (store, _clock, directory) = store_with_clock();
    store.seed_categories().unwrap();
    let category = store.categories().unwrap().into_iter().next().unwrap();

    let renamed = store.rename_category(category.id, "Chop money").unwrap();
    let again = store.rename_category(category.id, "Chop").unwrap();
    assert!(renamed.sync.updated_at > category.sync.updated_at);
    assert!(again.sync.updated_at > renamed.sync.updated_at);

    let account = store.create_account(&wallet(0)).unwrap();
    let row = store.record_transaction(&spend(account.id, 500)).unwrap();
    let confirmed_at = stamp_of(&store, row.id);
    store.delete_transaction(row.id).unwrap();
    let deleted = common::raw_connection(&directory)
        .query_row(
            "SELECT updated_at, deleted_at FROM transactions WHERE id = ?1",
            [row.id.to_string()],
            |found| Ok((found.get::<_, i64>(0)?, found.get::<_, i64>(1)?)),
        )
        .unwrap();
    let before = confirmed_at.unix_timestamp_nanos() / 1_000_000;
    assert!(
        i128::from(deleted.0) > before,
        "deleting must move the stamp on"
    );
    assert!(
        deleted.1 >= deleted.0 - 1,
        "deleted_at is the clock's, within the step"
    );
}
