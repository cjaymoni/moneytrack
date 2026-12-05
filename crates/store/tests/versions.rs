//! Every write of a synced row is stamped strictly after the one before it.
//!
//! The sync settles two copies of a row by `updated_at`, then device id
//! (`mt_sync::version`). Two different writes that carried the same stamp would look like
//! the same write, and the second would be ignored on every other device. So an edit is
//! stamped at least a millisecond after the version it replaces, whatever the clock says.
//!
//! One write is outside this on purpose: how far a series' planned rows have been written
//! (`generated_through`) is each device's own progress, not an edit; see `recurring.rs`.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::collections::HashMap;

use common::{FixedClock, NOW, cedis, key, ledger_file, raw_connection, spend, wallet};
use mt_core::enums::{
    BudgetPeriod, CategoryKind, Direction, InboxSource, MatchedField, RecurrenceFreq, TxStatus,
};
use mt_core::ids::{AccountId, CategoryId};
use mt_core::ingest::DateFormat;
use mt_core::ingest::csv::{self, AmountColumns, Delimiter, Mapping};
use mt_core::money::Currency;
use mt_store::{
    DEFAULT_WARN_BPS, Lesson, NewBudget, NewRecurring, NewTransaction, StatementImport, Store,
};
use tempfile::TempDir;
use time::macros::date;
use time::{Duration, OffsetDateTime, UtcOffset};

/// A store whose clock the test holds.
fn store_with_clock() -> (Store, std::sync::Arc<FixedClock>, TempDir) {
    let clock = FixedClock::at(NOW);
    let directory = TempDir::new().unwrap();
    let store = Store::open_with(&ledger_file(&directory), &key(), clock.clone()).unwrap();
    (store, clock, directory)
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
fn renames_are_stamped_strictly_later_too() {
    let (store, _clock, _directory) = store_with_clock();
    store.seed_categories().unwrap();
    let category = store.categories().unwrap().into_iter().next().unwrap();

    let renamed = store.rename_category(category.id, "Chop money").unwrap();
    let again = store.rename_category(category.id, "Chop").unwrap();

    assert!(renamed.sync.updated_at > category.sync.updated_at);
    assert_eq!(
        again.sync.updated_at,
        renamed.sync.updated_at + Duration::milliseconds(1)
    );
}

#[test]
fn an_edit_then_a_delete_in_the_same_millisecond_are_two_stamps() {
    let (store, _clock, directory) = store_with_clock();
    store.seed_categories().unwrap();
    let account = store.create_account(&wallet(0)).unwrap();
    let row = store.record_transaction(&spend(account.id, 500)).unwrap();
    let category = expense(&store);
    let filed = store.set_category(row.id, Some(category)).unwrap();

    store.delete_transaction(row.id).unwrap();

    let (updated_at, deleted_at): (i64, i64) = raw_connection(&directory)
        .query_row(
            "SELECT updated_at, deleted_at FROM transactions WHERE id = ?1",
            [row.id.to_string()],
            |found| Ok((found.get(0)?, found.get(1)?)),
        )
        .unwrap();
    assert_eq!(updated_at, millis(filed.sync.updated_at) + 1);
    // deleted_at is when it happened, never before the row's last write; updated_at, which
    // only orders the writes, is a millisecond past that.
    assert_eq!(deleted_at, millis(filed.sync.updated_at));
}

// ---------------------------------------------------- every other write path, pinned ----
//
// Each test pushes the rows it will touch a minute into the future, as a clock that has
// since been stepped back would leave them, then writes with the clock at NOW. The old
// rule, max(updated_at, now), would leave each stamp where it was; the store's rule must
// move every one exactly a millisecond on.

/// A minute after NOW, where the rows under test are put before each write.
fn ahead() -> i64 {
    millis(NOW + Duration::minutes(1))
}

fn millis(at: OffsetDateTime) -> i64 {
    // Floored, as the store floors (`sql::millis_from_instant`), so it holds before 1970 too.
    i64::try_from(at.unix_timestamp_nanos().div_euclid(1_000_000)).unwrap()
}

/// Puts every row of `table` at `at`.
fn put_at(directory: &TempDir, table: &str, at: i64) {
    raw_connection(directory)
        .execute(&format!("UPDATE {table} SET updated_at = ?1"), [at])
        .unwrap();
}

/// Each row's `updated_at` in `table`, by id.
fn stamps(directory: &TempDir, table: &str) -> HashMap<String, i64> {
    let connection = raw_connection(directory);
    let mut query = connection
        .prepare(&format!("SELECT id, updated_at FROM {table}"))
        .unwrap();
    query
        .query_map([], |found| Ok((found.get(0)?, found.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn expense(store: &Store) -> CategoryId {
    store
        .categories()
        .unwrap()
        .into_iter()
        .find(|category| category.kind == CategoryKind::Expense)
        .unwrap()
        .id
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

fn uber() -> Lesson {
    Lesson {
        matched_field: MatchedField::Counterparty,
        pattern: "Uber".to_owned(),
    }
}

fn rent(account_id: AccountId, category_id: Option<CategoryId>) -> NewRecurring {
    NewRecurring {
        account_id,
        direction: Direction::Out,
        amount: cedis(150_000),
        category_id,
        label: "Rent".to_owned(),
        counterparty: None,
        freq: RecurrenceFreq::Monthly,
        interval: 1,
        starts_on: date!(2026 - 12 - 01),
        ends_on: None,
        timezone: "Africa/Accra".to_owned(),
    }
}

#[test]
fn a_budget_changed_in_place_ended_and_replaced_or_deleted_moves_a_millisecond_on() {
    let (store, _clock, directory) = store_with_clock();
    let today = NOW.date();
    let limit = NewBudget {
        category_id: None,
        period: BudgetPeriod::Monthly,
        cap: cedis(50_000),
        warn_at_bps: DEFAULT_WARN_BPS,
    };
    let budget = store.create_budget(&limit, today).unwrap();

    put_at(&directory, "budgets", ahead());
    let changed = store
        .change_budget(budget.id, cedis(60_000), DEFAULT_WARN_BPS, today)
        .unwrap();
    assert_eq!(
        changed.id, budget.id,
        "changed in place, in its first period"
    );
    assert_eq!(
        stamps(&directory, "budgets")[&budget.id.to_string()],
        ahead() + 1
    );

    put_at(&directory, "budgets", ahead());
    let next_month = date!(2026 - 12 - 10);
    let successor = store
        .change_budget(budget.id, cedis(70_000), DEFAULT_WARN_BPS, next_month)
        .unwrap();
    assert_ne!(
        successor.id, budget.id,
        "ended and replaced from a later period"
    );
    assert_eq!(
        stamps(&directory, "budgets")[&budget.id.to_string()],
        ahead() + 1
    );

    put_at(&directory, "budgets", ahead());
    store.delete_budget(successor.id).unwrap();
    assert_eq!(
        stamps(&directory, "budgets")[&successor.id.to_string()],
        ahead() + 1
    );
}

#[test]
fn stopping_a_series_moves_it_and_its_removed_rows_a_millisecond_on() {
    let (store, _clock, directory) = store_with_clock();
    let account = store.create_account(&wallet(0)).unwrap();
    let series = store
        .create_recurring(&rent(account.id, None), NOW.date())
        .unwrap();
    let planned: Vec<String> = store
        .transactions_for_account(account.id)
        .unwrap()
        .into_iter()
        .filter(|row| row.recurring_id == Some(series.id))
        .map(|row| row.id.to_string())
        .collect();
    assert!(!planned.is_empty());

    put_at(&directory, "recurring", ahead());
    put_at(&directory, "transactions", ahead());
    store.stop_recurring(series.id).unwrap();

    assert_eq!(
        stamps(&directory, "recurring")[&series.id.to_string()],
        ahead() + 1
    );
    let rows = stamps(&directory, "transactions");
    for id in &planned {
        assert_eq!(rows[id], ahead() + 1, "planned row {id}");
    }
}

#[test]
fn a_planned_row_confirmed_by_merging_a_statement_line_moves_a_millisecond_on() {
    let (store, _clock, directory) = store_with_clock();
    let account = store.create_account(&wallet(0)).unwrap();
    let planned = store
        .record_transaction(&NewTransaction {
            status: TxStatus::Pending,
            ..spend(account.id, 150_000)
        })
        .unwrap();
    let mut text = String::from("Date,Description,Amount,Reference,Payee\n");
    text.push_str("2026-11-15,RENT NOV,-1500.00,,\n");
    let mapping = Mapping {
        delimiter: Delimiter::Comma,
        skip_rows: 0,
        has_header: true,
        date: 0,
        date_format: DateFormat::YearMonthDay,
        amount: AmountColumns::Signed { column: 2 },
        label: 1,
        counterparty: Some(4),
        reference: Some(3),
        balance: None,
    };
    let statement = csv::read(text.as_bytes(), &mapping, Currency::parse("GHS").unwrap()).unwrap();
    store
        .import_statement(
            &StatementImport {
                account_id: account.id,
                source: InboxSource::Csv,
                file_name: Some("nov.csv"),
                statement: &statement,
                mapping: None,
            },
            &UtcOffset::UTC,
        )
        .unwrap();
    let line = store.inbox().unwrap().lines.remove(0);

    put_at(&directory, "transactions", ahead());
    store.merge_line(line.id, planned.id).unwrap();

    assert_eq!(
        stamps(&directory, "transactions")[&planned.id.to_string()],
        ahead() + 1
    );
}

#[test]
fn filing_with_a_lesson_that_moves_a_learned_rule_moves_both_a_millisecond_on() {
    let (store, _clock, directory) = store_with_clock();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let eating_out = named(&store, "Eating out");
    let account = store.create_account(&wallet(0)).unwrap();
    let first = store
        .record_transaction(&NewTransaction {
            counterparty: Some("Uber".to_owned()),
            ..spend(account.id, 700)
        })
        .unwrap();
    let second = store
        .record_transaction(&NewTransaction {
            counterparty: Some("Uber".to_owned()),
            ..spend(account.id, 900)
        })
        .unwrap();
    store
        .file_many(&[first.id], Some(transport), Some(&uber()))
        .unwrap();
    let rule = stamps(&directory, "category_rules")
        .into_keys()
        .next()
        .unwrap();

    put_at(&directory, "category_rules", ahead());
    put_at(&directory, "transactions", ahead());
    store
        .file_many(&[second.id], Some(eating_out), Some(&uber()))
        .unwrap();

    assert_eq!(
        stamps(&directory, "category_rules")[&rule],
        ahead() + 1,
        "the rule moved"
    );
    assert_eq!(
        stamps(&directory, "transactions")[&second.id.to_string()],
        ahead() + 1
    );
}

#[test]
fn deleting_a_category_stamps_each_moved_row_from_its_own_last_write() {
    let (store, clock, directory) = store_with_clock();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let other = named(&store, "Eating out");
    let account = store.create_account(&wallet(0)).unwrap();
    let behind = store
        .record_transaction(&NewTransaction {
            category_id: Some(transport),
            ..spend(account.id, 500)
        })
        .unwrap();
    let in_front = store
        .record_transaction(&NewTransaction {
            category_id: Some(transport),
            counterparty: Some("Uber".to_owned()),
            ..spend(account.id, 700)
        })
        .unwrap();
    store
        .file_many(&[in_front.id], Some(transport), Some(&uber()))
        .unwrap();
    let series = store
        .create_recurring(&rent(account.id, Some(transport)), NOW.date())
        .unwrap();

    // One row left at NOW; the other, the series and the rule an hour ahead. The clock then
    // moves on ten minutes: past the first, still behind the rest.
    let far = millis(NOW + Duration::hours(1));
    raw_connection(&directory)
        .execute(
            "UPDATE transactions SET updated_at = ?2 WHERE id = ?1",
            rusqlite::params![in_front.id.to_string(), far],
        )
        .unwrap();
    put_at(&directory, "recurring", far);
    put_at(&directory, "category_rules", far);
    clock.advance(Duration::minutes(10));

    store.delete_category(transport, Some(other)).unwrap();

    let rows = stamps(&directory, "transactions");
    assert_eq!(
        rows[&behind.id.to_string()],
        millis(NOW + Duration::minutes(10)),
        "now is later"
    );
    assert_eq!(
        rows[&in_front.id.to_string()],
        far + 1,
        "a millisecond past its own"
    );
    assert_eq!(
        stamps(&directory, "recurring")[&series.id.to_string()],
        far + 1
    );
    assert!(
        stamps(&directory, "category_rules")
            .values()
            .all(|at| *at == far + 1)
    );
}

#[test]
fn deleting_a_category_with_nowhere_to_go_stamps_the_rules_it_removes() {
    let (store, _clock, directory) = store_with_clock();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");
    let account = store.create_account(&wallet(0)).unwrap();
    let row = store
        .record_transaction(&NewTransaction {
            counterparty: Some("Uber".to_owned()),
            ..spend(account.id, 700)
        })
        .unwrap();
    store
        .file_many(&[row.id], Some(transport), Some(&uber()))
        .unwrap();

    put_at(&directory, "category_rules", ahead());
    store.delete_category(transport, None).unwrap();

    let rules = stamps(&directory, "category_rules");
    assert_eq!(rules.len(), 1);
    assert!(rules.values().all(|at| *at == ahead() + 1));
}

#[test]
fn marking_a_planned_row_as_happened_moves_it_a_millisecond_on() {
    let (store, _clock, directory) = store_with_clock();
    let account = store.create_account(&wallet(0)).unwrap();
    let planned = store
        .record_transaction(&NewTransaction {
            status: TxStatus::Pending,
            ..spend(account.id, 150_000)
        })
        .unwrap();

    put_at(&directory, "transactions", ahead());
    let settled = store.mark_happened(planned.id).unwrap();

    assert_eq!(millis(settled.sync.updated_at), ahead() + 1);
}

#[test]
fn a_deleted_category_is_itself_stamped_a_millisecond_on() {
    let (store, _clock, directory) = store_with_clock();
    store.seed_categories().unwrap();
    let transport = named(&store, "Transport");

    put_at(&directory, "categories", ahead());
    store.delete_category(transport, None).unwrap();

    assert_eq!(
        stamps(&directory, "categories")[&transport.to_string()],
        ahead() + 1
    );
}
