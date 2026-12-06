//! The starting categories a build before revision 3 seeded, renamed on first open to the
//! ids every device now gives them.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::collections::HashMap;

use common::{
    FixedClock, NOW, as_revision, cedis, key, ledger_file, raw_connection, spend, wallet,
};
use mt_core::enums::{BudgetPeriod, CategoryKind, Direction, RecurrenceFreq};
use mt_core::ids::{CategoryId, NO_DEVICE};
use mt_core::starters::{self, SEEDED_AT, starter_id};
use mt_store::{NewBudget, NewCategory, NewRecurring, NewTransaction, Store};
use mt_sync::row::Row;
use tempfile::TempDir;
use time::macros::date;
use uuid::Uuid;

/// Every column that points at a category: (table, column).
const POINTING: &[(&str, &str)] = &[
    ("categories", "parent_id"),
    ("recurring", "category_id"),
    ("transactions", "category_id"),
    ("category_rules", "category_id"),
    ("budgets", "category_id"),
    ("inbox_items", "category_id"),
];

fn millis(at: time::OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos().div_euclid(1_000_000)).unwrap()
}

fn open(directory: &TempDir) -> Store {
    Store::open_with(&ledger_file(directory), &key(), FixedClock::at(NOW)).unwrap()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredCategory {
    id: String,
    name: String,
    created_at: i64,
    updated_at: i64,
    deleted_at: Option<i64>,
    device_id: String,
    dirty: bool,
}

/// Every category as stored, by id.
fn categories(directory: &TempDir) -> HashMap<String, StoredCategory> {
    let connection = raw_connection(directory);
    let mut statement = connection
        .prepare(
            "SELECT id, name, created_at, updated_at, deleted_at, device_id, dirty
             FROM categories",
        )
        .unwrap();
    statement
        .query_map([], |row| {
            Ok(StoredCategory {
                id: row.get(0)?,
                name: row.get(1)?,
                created_at: row.get(2)?,
                updated_at: row.get(3)?,
                deleted_at: row.get(4)?,
                device_id: row.get(5)?,
                dirty: row.get(6)?,
            })
        })
        .unwrap()
        .map(|row| {
            let row = row.unwrap();
            (row.id.clone(), row)
        })
        .collect()
}

/// What each referencing column holds, in [`POINTING`] order.
fn references(directory: &TempDir) -> Vec<String> {
    let connection = raw_connection(directory);
    POINTING
        .iter()
        .map(|(table, column)| {
            connection
                .query_row(
                    &format!("SELECT {column} FROM {table} WHERE {column} IS NOT NULL"),
                    [],
                    |row| row.get(0),
                )
                .unwrap()
        })
        .collect()
}

/// The ledger as a build before revision 3 left it.
struct Legacy {
    directory: TempDir,
    device: String,
    /// When the old build seeded: before anything else in the ledger.
    seeded: i64,
    /// Each starter's random id, in the starter list's order.
    old: Vec<String>,
}

const FOOD: usize = 0;
const EATING_OUT: usize = 1;
const TRANSPORT: usize = 2;
const AIRTIME: usize = 3;

/// A ledger with one row in every column that points at a category, each pointing at
/// Transport, rewritten the way a build before revision 3 left it: starters with random
/// ids, stamped when seeded, by this device, waiting to be sent.
///
/// Then: Food renamed, Eating out deleted, Airtime renamed and renamed back. The rest
/// untouched.
fn legacy() -> Legacy {
    let (store, directory) = common::store();
    store.seed_categories().unwrap();
    let transport: CategoryId = starter_id(starters::CATEGORIES[TRANSPORT].key);
    let account = store.create_account(&wallet(0)).unwrap();
    store
        .create_category(&NewCategory {
            name: "Trotro".to_owned(),
            kind: CategoryKind::Expense,
            parent_id: Some(transport),
        })
        .unwrap();
    store
        .create_recurring(
            &NewRecurring {
                account_id: account.id,
                direction: Direction::Out,
                amount: cedis(3_000),
                category_id: Some(transport),
                label: "Bus pass".to_owned(),
                counterparty: None,
                freq: RecurrenceFreq::Monthly,
                interval: 1,
                starts_on: date!(2027 - 06 - 01),
                ends_on: None,
                timezone: "Africa/Accra".to_owned(),
            },
            date!(2026 - 11 - 15),
        )
        .unwrap();
    store
        .record_transaction(&NewTransaction {
            category_id: Some(transport),
            ..spend(account.id, 500)
        })
        .unwrap();
    store
        .create_budget(
            &NewBudget {
                category_id: Some(transport),
                period: BudgetPeriod::Monthly,
                cap: cedis(20_000),
                warn_at_bps: 8_000,
            },
            date!(2026 - 11 - 15),
        )
        .unwrap();
    let device = store.device_id().to_string();
    drop(store);

    let connection = raw_connection(&directory);
    let now = millis(NOW);
    connection
        .execute_batch(&format!(
            "INSERT INTO category_rules (id, pattern, matched_field, category_id, created_at,
                     updated_at, device_id)
                 VALUES ('{rule}', 'trotro', 'label', '{transport}', {now}, {now}, '{device}');
             INSERT INTO inbox_items (id, source, received_at, fingerprint, direction,
                     amount_minor, currency, booked_at, label, status, category_id,
                     created_at, updated_at, device_id)
                 VALUES ('{line}', 'sms', {now}, 'fp-trotro', 'out', 500, 'GHS', {now},
                     'Trotro', 'pending', '{transport}', {now}, {now}, '{device}');",
            rule = Uuid::now_v7(),
            line = Uuid::now_v7(),
        ))
        .unwrap();

    let seeded = now - 60_000;
    // Renamed with every reference in one transaction, checked at its end.
    connection
        .execute_batch("BEGIN; PRAGMA defer_foreign_keys = ON;")
        .unwrap();
    let mut old = Vec::new();
    for starter in starters::CATEGORIES {
        let derived = starter_id(starter.key).to_string();
        let random = Uuid::now_v7().to_string();
        connection
            .execute(
                "UPDATE categories SET id = ?2, created_at = ?3, updated_at = ?3,
                     device_id = ?4, dirty = 1
                 WHERE id = ?1",
                rusqlite::params![derived, random, seeded, device],
            )
            .unwrap();
        for (table, column) in POINTING {
            connection
                .execute(
                    &format!("UPDATE {table} SET {column} = ?2 WHERE {column} = ?1"),
                    [&derived, &random],
                )
                .unwrap();
        }
        old.push(random);
    }
    connection
        .execute_batch(&format!(
            "UPDATE categories SET name = 'Groceries', updated_at = {renamed} WHERE id = '{food}';
             UPDATE categories SET deleted_at = {deleted}, updated_at = {deleted}
                 WHERE id = '{eating_out}';
             UPDATE categories SET updated_at = {renamed_back} WHERE id = '{airtime}';
             COMMIT;",
            renamed = seeded + 1_000,
            deleted = seeded + 2_000,
            renamed_back = seeded + 3_000,
            food = old[FOOD],
            eating_out = old[EATING_OUT],
            airtime = old[AIRTIME],
        ))
        .unwrap();
    as_revision(&connection, 2);
    Legacy {
        directory,
        device,
        seeded,
        old,
    }
}

#[test]
fn opening_a_file_from_before_revision_3_renames_its_starters() {
    let legacy = legacy();

    let store = open(&legacy.directory);

    let stored = categories(&legacy.directory);
    let seeded_at = millis(SEEDED_AT);
    let no_device = NO_DEVICE.to_string();
    for (index, starter) in starters::CATEGORIES.iter().enumerate() {
        let id = starter_id(starter.key).to_string();
        let row = stored
            .get(&id)
            .unwrap_or_else(|| panic!("{} is renamed", starter.key));
        assert!(!stored.contains_key(&legacy.old[index]), "{}", starter.key);
        let edited = |updated_at: i64| StoredCategory {
            id: id.clone(),
            name: row.name.clone(),
            created_at: legacy.seeded,
            updated_at,
            deleted_at: row.deleted_at,
            device_id: legacy.device.clone(),
            dirty: true,
        };
        let expected = match index {
            // An edit stays this device's edit, still to be sent.
            FOOD => {
                assert_eq!(row.name, "Groceries");
                edited(legacy.seeded + 1_000)
            }
            EATING_OUT => {
                assert_eq!(row.deleted_at, Some(legacy.seeded + 2_000));
                edited(legacy.seeded + 2_000)
            }
            // Renamed and back: its name is the starter's, but it was written since.
            AIRTIME => edited(legacy.seeded + 3_000),
            // Untouched: as every device seeds it now, by no device, not to be sent.
            _ => StoredCategory {
                id: id.clone(),
                name: starter.name.to_owned(),
                created_at: seeded_at,
                updated_at: seeded_at,
                deleted_at: None,
                device_id: no_device.clone(),
                dirty: false,
            },
        };
        assert_eq!(*row, expected, "{}", starter.key);
    }
    let transport = starter_id(starters::CATEGORIES[TRANSPORT].key).to_string();
    assert_eq!(
        references(&legacy.directory),
        vec![transport; POINTING.len()],
        "every reference followed Transport"
    );
    // Of the starters, only the three edits are left to send.
    let starter_ids: Vec<CategoryId> = starters::CATEGORIES
        .iter()
        .map(|starter| starter_id(starter.key))
        .collect();
    let mut unsent: Vec<CategoryId> = store
        .unsent(usize::MAX)
        .unwrap()
        .into_iter()
        .filter_map(|row| match row {
            Row::Category(category) if starter_ids.contains(&category.id) => Some(category.id),
            _ => None,
        })
        .collect();
    unsent.sort_by_key(|id| starter_ids.iter().position(|starter| starter == id));
    assert_eq!(
        unsent,
        vec![
            starter_ids[FOOD],
            starter_ids[EATING_OUT],
            starter_ids[AIRTIME]
        ]
    );
}

#[test]
fn a_device_seeded_since_holds_the_same_untouched_starters() {
    let legacy = legacy();
    drop(open(&legacy.directory));
    let (fresh, fresh_directory) = common::store();
    fresh.seed_categories().unwrap();
    drop(fresh);

    let renamed = categories(&legacy.directory);
    let seeded = categories(&fresh_directory);

    for (index, starter) in starters::CATEGORIES.iter().enumerate() {
        if [FOOD, EATING_OUT, AIRTIME].contains(&index) {
            continue;
        }
        let id = starter_id(starter.key).to_string();
        assert_eq!(renamed[&id], seeded[&id], "{}", starter.key);
    }
}

/// Changes one thing about the legacy seed, and checks the ledger is left as it was.
fn assert_left_alone(change: &str) {
    let legacy = legacy();
    raw_connection(&legacy.directory)
        .execute_batch(change)
        .unwrap();
    let before = categories(&legacy.directory);
    let references_before = references(&legacy.directory);

    drop(open(&legacy.directory));

    assert_eq!(categories(&legacy.directory), before);
    assert_eq!(references(&legacy.directory), references_before);
}

#[test]
fn a_ledger_whose_first_categories_were_not_seeded_together_is_left_alone() {
    assert_left_alone("UPDATE categories SET created_at = created_at - 1 WHERE sort_order = 5;");
}

#[test]
fn a_ledger_missing_a_starter_is_left_alone() {
    assert_left_alone(&format!(
        "DELETE FROM categories WHERE sort_order = {};",
        starters::CATEGORIES.len() - 1
    ));
}

#[test]
fn a_ledger_whose_starter_changed_side_is_left_alone() {
    assert_left_alone("UPDATE categories SET kind = 'income' WHERE sort_order = 0;");
}

#[test]
fn a_ledger_whose_starter_was_moved_under_another_is_left_alone() {
    assert_left_alone(
        "UPDATE categories SET parent_id = (SELECT id FROM categories WHERE sort_order = 1
                                            AND parent_id IS NULL)
             WHERE sort_order = 0 AND parent_id IS NULL;",
    );
}

/// A deletion in the very millisecond of the seeding leaves the stamps equal; it is still
/// a deletion, and still has to reach the other devices.
#[test]
fn a_starter_deleted_as_it_was_seeded_is_still_sent() {
    let legacy = legacy();
    let giving = starters::CATEGORIES
        .iter()
        .position(|starter| starter.key == "giving")
        .unwrap();
    raw_connection(&legacy.directory)
        .execute(
            "UPDATE categories SET deleted_at = created_at WHERE id = ?1",
            [&legacy.old[giving]],
        )
        .unwrap();

    drop(open(&legacy.directory));

    let row = &categories(&legacy.directory)[&starter_id("giving").to_string()];
    assert_eq!(
        (row.deleted_at, row.dirty, row.device_id.as_str()),
        (Some(legacy.seeded), true, legacy.device.as_str())
    );
}

#[test]
fn a_rule_pack_category_made_with_the_starters_is_not_taken_for_one() {
    let legacy = legacy();
    raw_connection(&legacy.directory)
        .execute_batch(&format!(
            "INSERT INTO categories (id, name, kind, is_system, sort_order, created_at,
                     updated_at, device_id)
                 VALUES ('{id}', 'Pack income', 'income', 1, 0, {seeded}, {seeded}, '{device}');",
            id = Uuid::now_v7(),
            seeded = legacy.seeded,
            device = legacy.device,
        ))
        .unwrap();

    drop(open(&legacy.directory));

    let food = starter_id(starters::CATEGORIES[FOOD].key).to_string();
    assert_eq!(categories(&legacy.directory)[&food].name, "Groceries");
}

#[test]
fn a_ledger_seeded_with_the_ids_already_is_left_alone() {
    let (store, directory) = common::store();
    store.seed_categories().unwrap();
    drop(store);
    as_revision(&raw_connection(&directory), 2);
    let before = categories(&directory);

    drop(open(&directory));

    assert_eq!(categories(&directory), before);
}

#[test]
fn a_ledger_with_no_categories_opens() {
    let (store, directory) = common::store();
    drop(store);
    as_revision(&raw_connection(&directory), 2);

    let store = open(&directory);

    assert!(categories(&directory).is_empty());
    assert!(store.seed_categories().unwrap());
}

/// Another category already holds a starter's derived id: that starter keeps its own, and
/// the others are still renamed around it.
#[test]
fn a_starter_whose_id_is_taken_keeps_its_own() {
    let legacy = legacy();
    let taken = starter_id(starters::CATEGORIES[TRANSPORT].key).to_string();
    raw_connection(&legacy.directory)
        .execute_batch(&format!(
            "UPDATE categories SET id = '{taken}' WHERE name = 'Trotro';"
        ))
        .unwrap();

    drop(open(&legacy.directory));

    let stored = categories(&legacy.directory);
    assert!(
        stored.contains_key(&legacy.old[TRANSPORT]),
        "Transport keeps its id"
    );
    assert_eq!(stored[&taken].name, "Trotro", "the other category keeps it");
    let renamed = starter_id(starters::CATEGORIES[FOOD].key).to_string();
    assert!(stored.contains_key(&renamed), "the rest are renamed");
}
