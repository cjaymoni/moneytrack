//! Two devices trading rows: what goes out, what comes in, and which copy wins.
//!
//! Each test opens two (or three) stores, each with its own device id and clock, and moves
//! rows between them the way the sync will: read what is unsent, apply it on the other
//! device, mark it sent.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use common::{FixedClock, NOW, cedis, ghs, key, ledger_file, raw_connection, spend, wallet};
use mt_core::enums::{
    AccountKind, BudgetPeriod, CategoryKind, Direction, MatchedField, RecurrenceFreq, RuleOrigin,
    TxSource, TxStatus,
};
use mt_core::ids::{DeviceId, RulePackId, TransferId};
use mt_core::model::Category;
use mt_core::money::{Currency, Money};
use mt_store::{
    Applied, DEFAULT_WARN_BPS, Lesson, NewAccount, NewBudget, NewRecurring, Overwritten, Store,
    StoreError, Table,
};
use mt_sync::row::Row;
use tempfile::TempDir;
use time::macros::date;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

/// One installation: its store, its clock and the folder its file lives in.
struct Device {
    store: Store,
    clock: Arc<FixedClock>,
    directory: TempDir,
}

fn device() -> Device {
    let clock = FixedClock::at(NOW);
    let directory = TempDir::new().unwrap();
    let store = Store::open_with(&ledger_file(&directory), &key(), clock.clone()).unwrap();
    Device {
        store,
        clock,
        directory,
    }
}

/// Everything `from` has not sent, applied on `to`, then marked sent on `from`.
fn send(from: &Device, to: &Device) -> Applied {
    let rows = from.store.unsent(usize::MAX).unwrap();
    let applied = to.store.apply_incoming(&rows).unwrap();
    from.store.mark_sent(&rows).unwrap();
    applied
}

/// Every row `device` holds, read back through the store's own readers, by id. Marks
/// every row unsent to do it, so call it last.
fn everything(device: &Device) -> HashMap<Uuid, Row> {
    raw_connection(&device.directory)
        .execute_batch(
            "UPDATE accounts SET dirty = 1; UPDATE categories SET dirty = 1;
             UPDATE recurring SET dirty = 1; UPDATE transactions SET dirty = 1;
             UPDATE category_rules SET dirty = 1; UPDATE budgets SET dirty = 1;",
        )
        .unwrap();
    by_id(device.store.unsent(usize::MAX).unwrap())
}

/// Every row `device` holds, as [`everything`] reads them; then every row is marked sent,
/// so the test goes on from a device with nothing waiting to go.
fn held(device: &Device) -> HashMap<Uuid, Row> {
    let rows = everything(device);
    raw_connection(&device.directory)
        .execute_batch(
            "UPDATE accounts SET dirty = 0; UPDATE categories SET dirty = 0;
             UPDATE recurring SET dirty = 0; UPDATE transactions SET dirty = 0;
             UPDATE category_rules SET dirty = 0; UPDATE budgets SET dirty = 0;",
        )
        .unwrap();
    rows
}

fn by_id(rows: Vec<Row>) -> HashMap<Uuid, Row> {
    rows.into_iter().map(|row| (row.id(), row)).collect()
}

/// How far `device` has written the series `id`.
fn generated_through(device: &Device, id: Uuid) -> Option<String> {
    raw_connection(&device.directory)
        .query_row(
            "SELECT generated_through FROM recurring WHERE id = ?1",
            [id.to_string()],
            |row| row.get(0),
        )
        .unwrap()
}

fn expense_categories(store: &Store) -> Vec<Category> {
    store
        .categories()
        .unwrap()
        .into_iter()
        .filter(|category| category.kind == CategoryKind::Expense)
        .collect()
}

fn transaction(row: &Row) -> &mt_core::model::Transaction {
    match row {
        Row::Transaction(transaction) => transaction,
        other => panic!("expected a transaction, got {other:?}"),
    }
}

#[test]
fn a_row_made_on_one_device_arrives_whole_on_the_other() {
    let (phone, mac) = (device(), device());
    let account = phone.store.create_account(&wallet(10_000)).unwrap();
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    let sent = by_id(phone.store.unsent(usize::MAX).unwrap());

    let applied = send(&phone, &mac);

    assert_eq!(applied.inserted, 2);
    assert_eq!(
        mac.store.accounts().unwrap(),
        phone.store.accounts().unwrap()
    );
    assert_eq!(
        mac.store.transactions_for_account(account.id).unwrap(),
        phone.store.transactions_for_account(account.id).unwrap()
    );
    // Sent, so nothing is left to send; and what arrived is not the Mac's to pass on.
    assert!(phone.store.unsent(usize::MAX).unwrap().is_empty());
    assert!(mac.store.unsent(usize::MAX).unwrap().is_empty());
    // The other device's id is kept as the last writer.
    assert_eq!(
        mac.store.accounts().unwrap()[0].sync.device_id,
        phone.store.device_id()
    );
    assert_eq!(everything(&mac), sent);
}

#[test]
fn every_synced_table_arrives_column_for_column() {
    let (phone, mac) = (device(), device());
    // Every device seeds its own on first open; untouched starters do not travel.
    for device in [&phone, &mac] {
        device.store.seed_categories().unwrap();
    }
    let account = phone.store.create_account(&wallet(10_000)).unwrap();
    let food = expense_categories(&phone.store)[0].clone();
    let snacks = phone
        .store
        .create_category(&mt_store::NewCategory {
            name: "Snacks".to_owned(),
            kind: CategoryKind::Expense,
            parent_id: Some(food.id),
        })
        .unwrap();
    let row = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone
        .store
        .file_many(
            &[row.id],
            Some(snacks.id),
            Some(&Lesson {
                matched_field: MatchedField::Label,
                pattern: "Trotro".to_owned(),
            }),
        )
        .unwrap();
    phone
        .store
        .create_recurring(&rent(account.id), date!(2026 - 11 - 15))
        .unwrap();
    phone
        .store
        .create_budget(
            &NewBudget {
                category_id: Some(food.id),
                period: BudgetPeriod::Monthly,
                cap: cedis(50_000),
                warn_at_bps: DEFAULT_WARN_BPS,
            },
            date!(2026 - 11 - 15),
        )
        .unwrap();
    let sent = by_id(phone.store.unsent(usize::MAX).unwrap());
    for table in ["account", "category", "series", "row", "rule", "budget"] {
        assert!(
            sent.values().any(|row| kind(row) == table),
            "the test sends at least one {table}"
        );
    }

    send(&phone, &mac);
    // What was not sent, each wrote itself: the starters on opening, the planned rows here.
    mac.store.top_up(date!(2026 - 11 - 15)).unwrap();

    let on_mac = everything(&mac);
    assert!(sent.iter().all(|(id, row)| on_mac.get(id) == Some(row)));
    assert_eq!(on_mac, everything(&phone));
}

fn kind(row: &Row) -> &'static str {
    match row {
        Row::Account(_) => "account",
        Row::Category(_) => "category",
        Row::Recurring(_) => "series",
        Row::Transaction(_) => "row",
        Row::CategoryRule(_) => "rule",
        Row::Budget(_) => "budget",
    }
}

fn rent(account_id: mt_core::ids::AccountId) -> NewRecurring {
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

/// A newer copy of each kind of row, every field but the id changed, replaces every column.
#[test]
fn a_newer_copy_replaces_every_column_of_every_table() {
    let (phone, mac) = (device(), device());
    // Every device seeds its own on first open; untouched starters do not travel.
    for device in [&phone, &mac] {
        device.store.seed_categories().unwrap();
    }
    let account = phone.store.create_account(&wallet(10_000)).unwrap();
    let other_account = phone
        .store
        .create_account(&NewAccount {
            name: "Bank".to_owned(),
            ..wallet(0)
        })
        .unwrap();
    let spare = phone
        .store
        .create_account(&NewAccount {
            name: "Spare".to_owned(),
            ..wallet(0)
        })
        .unwrap();
    let spending = expense_categories(&phone.store);
    let income = phone
        .store
        .categories()
        .unwrap()
        .into_iter()
        .find(|category| category.kind == CategoryKind::Income)
        .unwrap();
    let row = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    phone
        .store
        .file_many(
            &[row.id],
            Some(spending[0].id),
            Some(&Lesson {
                matched_field: MatchedField::Label,
                pattern: "Trotro".to_owned(),
            }),
        )
        .unwrap();
    let series = phone
        .store
        .create_recurring(&rent(account.id), date!(2026 - 11 - 15))
        .unwrap();
    phone
        .store
        .create_budget(
            &NewBudget {
                category_id: Some(spending[0].id),
                period: BudgetPeriod::Monthly,
                cap: cedis(50_000),
                warn_at_bps: DEFAULT_WARN_BPS,
            },
            date!(2026 - 11 - 15),
        )
        .unwrap();
    let first = phone.store.unsent(usize::MAX).unwrap();
    send(&phone, &mac);
    let before = held(&mac);

    let later = NOW + Duration::hours(1);
    let writer = DeviceId::from(Uuid::now_v7());
    let usd = Currency::parse("USD").unwrap();
    let restamp = |sync: &mut mt_core::model::SyncMeta| {
        sync.created_at = NOW - Duration::days(1);
        sync.updated_at = later;
        sync.deleted_at = Some(later);
        sync.device_id = writer;
    };
    // The category to change: the last spending one, which nothing is filed under.
    let changed_category = spending.last().unwrap().id;
    // The starter to change was never sent: both devices seeded it.
    let starter = before[changed_category.as_uuid()].clone();
    let newer: Vec<Row> = first
        .iter()
        .chain(core::iter::once(&starter))
        .filter_map(|row| {
            let mut row = row.clone();
            match &mut row {
                Row::Account(account) if account.id == spare.id => {
                    account.name = "Savings".to_owned();
                    account.kind = AccountKind::Bank;
                    account.currency = usd;
                    account.opening_balance = Money::new(77, usd);
                    account.sort_order = 9;
                    account.archived_at = Some(later);
                    restamp(&mut account.sync);
                }
                Row::Category(category) if category.id == changed_category => {
                    category.name = "Moved".to_owned();
                    category.kind = CategoryKind::Income;
                    category.parent_id = Some(income.id);
                    category.icon = Some("cart".to_owned());
                    category.is_system = !category.is_system;
                    category.sort_order = 99;
                    restamp(&mut category.sync);
                }
                Row::Recurring(rule) if rule.id == series.id => {
                    rule.name = "Rent, new flat".to_owned();
                    rule.account_id = other_account.id;
                    rule.direction = Direction::In;
                    rule.amount = cedis(999);
                    rule.category_id = Some(spending[1].id);
                    rule.label = "New flat".to_owned();
                    rule.counterparty = Some("Landlord".to_owned());
                    rule.freq = RecurrenceFreq::Weekly;
                    rule.interval = 2;
                    rule.by_month_day = None;
                    rule.by_weekday = Some(2);
                    rule.starts_on = date!(2026 - 12 - 02);
                    rule.ends_on = Some(date!(2027 - 06 - 30));
                    rule.timezone = "Africa/Lagos".to_owned();
                    // Never taken from another device.
                    rule.generated_through = Some(date!(2030 - 01 - 01));
                    restamp(&mut rule.sync);
                }
                // The row recorded by hand; the series' planned rows stay as they are.
                Row::Transaction(changed) if changed.recurring_id.is_none() => {
                    changed.account_id = other_account.id;
                    changed.direction = Direction::In;
                    changed.amount = cedis(321);
                    changed.booked_at = NOW - Duration::days(3);
                    // A transfer leg is never filed: the category goes as the transfer comes.
                    changed.category_id = None;
                    changed.transfer_id = Some(TransferId::from(Uuid::now_v7()));
                    changed.label = "Moved money".to_owned();
                    changed.counterparty = Some("Me".to_owned());
                    changed.note = Some("between my own".to_owned());
                    changed.status = TxStatus::Pending;
                    // An adjustment, so the count it records is a column to replace too.
                    changed.source = TxSource::Adjustment;
                    changed.counted = Some(cedis(400));
                    changed.source_ref = Some("import:1".to_owned());
                    changed.external_id = Some("BANK-REF-9".to_owned());
                    changed.recurring_id = Some(series.id);
                    restamp(&mut changed.sync);
                }
                Row::CategoryRule(rule) => {
                    rule.pattern = "^trotro$".to_owned();
                    rule.matched_field = MatchedField::Counterparty;
                    rule.category_id = spending[1].id;
                    rule.priority = 7;
                    rule.is_regex = true;
                    rule.enabled = false;
                    rule.origin = RuleOrigin::Pack;
                    rule.pack_id = Some(RulePackId::from(Uuid::now_v7()));
                    restamp(&mut rule.sync);
                }
                Row::Budget(budget) => {
                    budget.category_id = Some(spending[1].id);
                    budget.period = BudgetPeriod::Yearly;
                    budget.cap = Money::new(5_000, usd);
                    budget.starts_on = date!(2026 - 01 - 01);
                    budget.ends_on = Some(date!(2026 - 12 - 31));
                    budget.warn_at_bps = 5_000;
                    restamp(&mut budget.sync);
                }
                _ => return None,
            }
            Some(row)
        })
        .collect();
    for table in ["account", "category", "series", "row", "rule", "budget"] {
        assert!(
            newer.iter().any(|row| kind(row) == table),
            "the test changes at least one {table}"
        );
    }

    let applied = mac.store.apply_incoming(&newer).unwrap();

    assert_eq!(applied.replaced, newer.len());
    assert!(applied.overwritten.is_empty());
    let mut expected = before;
    for row in newer {
        let row = match row {
            Row::Recurring(rule) => Row::Recurring(mt_core::model::RecurringRule {
                generated_through: None,
                ..rule
            }),
            other => other,
        };
        expected.insert(row.id(), row);
    }
    assert_eq!(everything(&mac), expected);
}

#[test]
fn a_newer_edit_wins_on_both_devices_whichever_sends_first() {
    let (phone, mac) = (device(), device());
    // Every device seeds its own on first open; untouched starters do not travel.
    for device in [&phone, &mac] {
        device.store.seed_categories().unwrap();
    }
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let row = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    send(&phone, &mac);
    let spending = expense_categories(&phone.store);

    phone.clock.advance(Duration::minutes(1));
    phone
        .store
        .set_category(row.id, Some(spending[0].id))
        .unwrap();
    mac.clock.advance(Duration::minutes(2));
    let winner = mac
        .store
        .set_category(row.id, Some(spending[1].id))
        .unwrap();

    // The phone's older edit reaches the Mac first, and is kept out.
    let applied = send(&phone, &mac);
    assert_eq!((applied.kept, applied.replaced), (1, 0));
    assert_eq!(
        mac.store.unsent(usize::MAX).unwrap().len(),
        1,
        "the Mac's edit still goes out"
    );
    // Then the Mac's newer one replaces the phone's, which was already sent.
    let applied = send(&mac, &phone);
    assert_eq!((applied.kept, applied.replaced), (0, 1));
    assert!(applied.overwritten.is_empty());

    for device in [&phone, &mac] {
        assert_eq!(
            device.store.transactions_for_account(account.id).unwrap(),
            vec![winner.clone()]
        );
    }
}

#[test]
fn an_unsent_edit_that_loses_is_reported_and_never_goes_out() {
    let (phone, mac) = (device(), device());
    // Every device seeds its own on first open; untouched starters do not travel.
    for device in [&phone, &mac] {
        device.store.seed_categories().unwrap();
    }
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let row = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    send(&phone, &mac);
    let spending = expense_categories(&phone.store);

    phone.clock.advance(Duration::minutes(1));
    phone
        .store
        .set_category(row.id, Some(spending[0].id))
        .unwrap();
    mac.clock.advance(Duration::minutes(2));
    let winner = mac
        .store
        .set_category(row.id, Some(spending[1].id))
        .unwrap();

    let applied = send(&mac, &phone);

    assert_eq!(
        applied.overwritten,
        vec![Overwritten {
            table: Table::Transactions,
            id: *row.id.as_uuid()
        }]
    );
    assert!(
        phone.store.unsent(usize::MAX).unwrap().is_empty(),
        "the lost edit is not sent"
    );
    assert_eq!(
        phone.store.transactions_for_account(account.id).unwrap(),
        vec![winner]
    );
}

#[test]
fn the_same_write_seen_again_changes_nothing_and_tells_no_screen() {
    let (phone, mac) = (device(), device());
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    let rows = phone.store.unsent(usize::MAX).unwrap();
    mac.store.apply_incoming(&rows).unwrap();
    let revision = mac.store.revision();

    let applied = mac.store.apply_incoming(&rows).unwrap();

    assert_eq!(
        applied,
        Applied {
            same: 2,
            ..Applied::default()
        }
    );
    assert_eq!(mac.store.revision(), revision);
}

#[test]
fn an_empty_batch_is_nothing_to_do() {
    let mac = device();
    assert_eq!(mac.store.apply_incoming(&[]).unwrap(), Applied::default());
    assert_eq!(mac.store.mark_sent(&[]).unwrap(), 0);
    assert_eq!(mac.store.revision(), 0);
}

#[test]
fn a_deletion_newer_than_an_edit_wins() {
    let (phone, mac) = (device(), device());
    // Every device seeds its own on first open; untouched starters do not travel.
    for device in [&phone, &mac] {
        device.store.seed_categories().unwrap();
    }
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let row = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    send(&phone, &mac);

    mac.clock.advance(Duration::minutes(1));
    mac.store
        .set_category(row.id, Some(expense_categories(&mac.store)[0].id))
        .unwrap();
    phone.clock.advance(Duration::minutes(2));
    phone.store.delete_transaction(row.id).unwrap();
    send(&mac, &phone);
    send(&phone, &mac);

    for device in [&phone, &mac] {
        assert!(
            device
                .store
                .transactions_for_account(account.id)
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn an_edit_newer_than_a_deletion_brings_the_row_back() {
    let (phone, mac) = (device(), device());
    // Every device seeds its own on first open; untouched starters do not travel.
    for device in [&phone, &mac] {
        device.store.seed_categories().unwrap();
    }
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let row = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    send(&phone, &mac);

    phone.clock.advance(Duration::minutes(1));
    phone.store.delete_transaction(row.id).unwrap();
    mac.clock.advance(Duration::minutes(2));
    let edited = mac
        .store
        .set_category(row.id, Some(expense_categories(&mac.store)[0].id))
        .unwrap();
    send(&phone, &mac);
    send(&mac, &phone);

    for device in [&phone, &mac] {
        assert_eq!(
            device.store.transactions_for_account(account.id).unwrap(),
            vec![edited.clone()]
        );
    }
}

#[test]
fn a_batch_may_carry_a_row_before_the_one_it_points_at() {
    let (phone, mac) = (device(), device());
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    let mut rows = phone.store.unsent(usize::MAX).unwrap();
    rows.reverse();
    assert!(matches!(rows[0], Row::Transaction(_)));

    let applied = mac.store.apply_incoming(&rows).unwrap();

    assert_eq!(applied.inserted, 2);
    assert_eq!(
        mac.store
            .transactions_for_account(account.id)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_row_pointing_at_one_never_sent_is_refused_naming_it_and_nothing_is_written() {
    let (phone, mac) = (device(), device());
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let row = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    let rows: Vec<Row> = phone
        .store
        .unsent(usize::MAX)
        .unwrap()
        .into_iter()
        .filter(|sent| sent.id() != *account.id.as_uuid())
        .collect();

    let refused = mac.store.apply_incoming(&rows).unwrap_err();

    match refused {
        // Another device's changes could still bring the account: waiting, not a conflict.
        StoreError::Waiting { entity, reason } => {
            assert_eq!(entity, "transaction");
            assert_eq!(
                reason,
                format!(
                    "{} from another device points at an account this device does not have yet",
                    row.id
                )
            );
        }
        other => panic!("expected a refusal naming the row, got {other:?}"),
    }
    assert!(
        mac.store.accounts().unwrap().is_empty(),
        "the account in the batch is not written either"
    );
    assert_eq!(mac.store.revision(), 0);
}

#[test]
fn a_row_the_model_refuses_is_refused_whole() {
    let (phone, mac) = (device(), device());
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    let rows: Vec<Row> = phone
        .store
        .unsent(usize::MAX)
        .unwrap()
        .into_iter()
        .map(|row| match row {
            Row::Transaction(mut transaction) => {
                transaction.sync.updated_at = transaction.sync.created_at - Duration::seconds(1);
                Row::Transaction(transaction)
            }
            other => other,
        })
        .collect();

    let refused = mac.store.apply_incoming(&rows).unwrap_err();

    assert!(
        matches!(
            refused,
            StoreError::Invalid {
                entity: "transaction",
                ..
            }
        ),
        "{refused:?}"
    );
    assert!(mac.store.accounts().unwrap().is_empty());
}

#[test]
fn a_write_the_schema_refuses_is_refused_whole_and_says_which_row() {
    // Two devices importing the same statement line, each making its own row, until the
    // statements rule settles them by bank reference.
    let (phone, mac) = (device(), device());
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    send(&phone, &mac);
    let mut rows = phone.store.unsent(usize::MAX).unwrap();
    assert!(rows.is_empty());
    let original = mac.store.transactions_for_account(account.id).unwrap()[0].clone();
    for (id, label) in [
        (Uuid::now_v7(), "Line one"),
        (Uuid::now_v7(), "Line one again"),
    ] {
        rows.push(Row::Transaction(mt_core::model::Transaction {
            id: id.into(),
            label: label.to_owned(),
            external_id: Some("BANK-REF-1".to_owned()),
            ..original.clone()
        }));
    }
    let revision = mac.store.revision();

    let refused = mac.store.apply_incoming(&rows).unwrap_err();

    match refused {
        StoreError::Conflict { entity, reason } => {
            assert_eq!(entity, "transaction");
            assert!(reason.contains(&rows[1].id().to_string()), "{reason}");
            assert!(
                reason.contains("a second row where one must stand"),
                "{reason}"
            );
            assert!(
                reason.contains("external_id"),
                "SQLite's message names the index: {reason}"
            );
        }
        other => panic!("expected a conflict, got {other:?}"),
    }
    assert_eq!(
        mac.store.transactions_for_account(account.id).unwrap(),
        vec![original]
    );
    assert_eq!(mac.store.revision(), revision);
}

#[test]
fn two_copies_of_one_row_settle_on_the_newer_whichever_comes_first() {
    let (phone, mac, tablet) = (device(), device(), device());
    // Every device seeds its own on first open; untouched starters do not travel.
    for device in [&phone, &mac, &tablet] {
        device.store.seed_categories().unwrap();
    }
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let row = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    let older = phone.store.unsent(usize::MAX).unwrap();
    phone.clock.advance(Duration::minutes(1));
    let newest = phone
        .store
        .set_category(row.id, Some(expense_categories(&phone.store)[0].id))
        .unwrap();
    let newer = phone.store.unsent(usize::MAX).unwrap();
    // Each batch carries the account too, so either applies alone.
    let newer_first: Vec<Row> = newer.iter().chain(older.iter()).cloned().collect();
    let older_first: Vec<Row> = older.iter().chain(newer.iter()).cloned().collect();

    let on_mac = mac.store.apply_incoming(&newer_first).unwrap();
    let on_tablet = tablet.store.apply_incoming(&older_first).unwrap();

    // Counted in copies: every row comes twice, and only the row edited between the two
    // reads differs between them.
    let n = older.len();
    assert_eq!(newer.len(), n);
    let counts = |applied: &Applied| {
        (
            applied.inserted,
            applied.replaced,
            applied.kept,
            applied.same,
        )
    };
    assert_eq!(counts(&on_mac), (n, 0, 1, n - 1));
    assert_eq!(counts(&on_tablet), (n, 1, 0, n - 1));

    for device in [&mac, &tablet] {
        let rows = device.store.transactions_for_account(account.id).unwrap();
        assert_eq!(rows, vec![newest.clone()]);
    }
}

#[test]
fn an_edit_made_after_rows_were_read_out_stays_unsent() {
    let phone = device();
    phone.store.seed_categories().unwrap();
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let row = phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    let read_out = phone.store.unsent(usize::MAX).unwrap();
    let edited = phone
        .store
        .set_category(row.id, Some(expense_categories(&phone.store)[0].id))
        .unwrap();

    let marked = phone.store.mark_sent(&read_out).unwrap();

    let left = phone.store.unsent(usize::MAX).unwrap();
    assert_eq!(left.len(), 1, "only the edited row is left");
    assert_eq!(transaction(&left[0]), &edited);
    // The categories and the account went out as read.
    assert_eq!(marked, read_out.len() - 1);
}

#[test]
fn unsent_rows_come_in_batches_with_what_they_point_at_first() {
    let phone = device();
    let account = phone.store.create_account(&wallet(0)).unwrap();
    for minor in [100, 200, 300] {
        phone
            .store
            .record_transaction(&spend(account.id, minor))
            .unwrap();
    }

    let first = phone.store.unsent(2).unwrap();
    assert!(matches!(first[0], Row::Account(_)));
    assert_eq!(first.len(), 2);
    phone.store.mark_sent(&first).unwrap();
    let rest = phone.store.unsent(10).unwrap();

    let amounts: Vec<i64> = first[1..]
        .iter()
        .chain(rest.iter())
        .map(|row| transaction(row).amount.minor())
        .collect();
    assert_eq!(amounts, vec![100, 200, 300]);
    assert!(phone.store.unsent(0).unwrap().is_empty());
}

#[test]
fn a_subcategory_goes_after_its_category_even_made_on_a_clock_set_back() {
    let (phone, mac) = (device(), device());
    let parent = phone
        .store
        .create_category(&mt_store::NewCategory {
            name: "Transport".to_owned(),
            kind: CategoryKind::Expense,
            parent_id: None,
        })
        .unwrap();
    phone.clock.advance(-Duration::hours(1));
    let child = phone
        .store
        .create_category(&mt_store::NewCategory {
            name: "Trotro".to_owned(),
            kind: CategoryKind::Expense,
            parent_id: Some(parent.id),
        })
        .unwrap();
    assert!(child.sync.created_at < parent.sync.created_at);

    // Sent one at a time, the subcategory must not go first.
    let first = phone.store.unsent(1).unwrap();
    assert_eq!(first[0].id(), *parent.id.as_uuid());
    mac.store.apply_incoming(&first).unwrap();
    phone.store.mark_sent(&first).unwrap();
    send(&phone, &mac);

    assert_eq!(mac.store.categories().unwrap().len(), 2);
}

#[test]
fn how_far_a_series_is_written_stays_with_each_device() {
    let (phone, mac) = (device(), device());
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let series = phone
        .store
        .create_recurring(&rent(account.id), date!(2026 - 11 - 15))
        .unwrap();
    let id = *series.id.as_uuid();
    let phone_progress = generated_through(&phone, id);
    assert!(phone_progress.is_some(), "the phone wrote the planned rows");
    let sent = phone.store.unsent(usize::MAX).unwrap();
    let Some(Row::Recurring(sent_series)) = sent.iter().find(|row| row.id() == id) else {
        panic!("the series is sent");
    };
    assert_eq!(sent_series.generated_through, None, "progress is not sent");

    send(&phone, &mac);
    assert_eq!(
        generated_through(&mac, id),
        None,
        "a new series starts with none here"
    );

    // The Mac stops the series, and the phone takes the stop but keeps its own progress.
    mac.clock.advance(Duration::minutes(1));
    mac.store.stop_recurring(series.id).unwrap();
    let applied = send(&mac, &phone);

    assert!(applied.replaced >= 1);
    assert!(phone.store.recurring_rules().unwrap().is_empty());
    assert_eq!(generated_through(&phone, id), phone_progress);
}

#[test]
fn a_stamp_with_finer_digits_than_the_store_keeps_is_the_same_write() {
    let (phone, mac) = (device(), device());
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let rows = phone.store.unsent(usize::MAX).unwrap();
    mac.store.apply_incoming(&rows).unwrap();
    let finer: Vec<Row> = rows
        .into_iter()
        .map(|row| match row {
            Row::Account(mut account) => {
                account.sync.updated_at += Duration::microseconds(400);
                Row::Account(account)
            }
            other => other,
        })
        .collect();

    let applied = mac.store.apply_incoming(&finer).unwrap();

    assert_eq!(applied.same, 1);
    assert_eq!(mac.store.account(account.id).unwrap(), account);
    // And it marks the same write sent on the device that made it.
    assert_eq!(phone.store.mark_sent(&finer).unwrap(), 1);
}

#[test]
fn a_stamp_before_1970_round_trips() {
    let (phone, mac) = (device(), device());
    phone
        .clock
        .advance(OffsetDateTime::UNIX_EPOCH - NOW - Duration::microseconds(1_500));
    phone.store.create_account(&wallet(0)).unwrap();
    let sent = by_id(phone.store.unsent(usize::MAX).unwrap());

    send(&phone, &mac);

    assert!(
        phone.store.unsent(usize::MAX).unwrap().is_empty(),
        "marked sent at its floored stamp"
    );
    assert_eq!(everything(&mac), sent);
}

#[test]
fn a_subcategory_whose_category_never_came_is_refused_naming_it() {
    let (phone, mac) = (device(), device());
    let parent = phone
        .store
        .create_category(&mt_store::NewCategory {
            name: "Transport".to_owned(),
            kind: CategoryKind::Expense,
            parent_id: None,
        })
        .unwrap();
    let child = phone
        .store
        .create_category(&mt_store::NewCategory {
            name: "Trotro".to_owned(),
            kind: CategoryKind::Expense,
            parent_id: Some(parent.id),
        })
        .unwrap();
    let rows: Vec<Row> = phone
        .store
        .unsent(usize::MAX)
        .unwrap()
        .into_iter()
        .filter(|row| row.id() != *parent.id.as_uuid())
        .collect();

    let refused = mac.store.apply_incoming(&rows).unwrap_err();

    let StoreError::Waiting { entity, reason } = refused else {
        panic!("expected the subcategory to wait for its category, got {refused:?}");
    };
    assert_eq!(entity, "category");
    assert_eq!(
        reason,
        format!(
            "{} from another device points at a category this device does not have yet",
            child.id
        )
    );
    assert!(mac.store.categories().unwrap().is_empty());
}

#[test]
fn a_planned_row_whose_series_never_came_is_refused_naming_it() {
    let (phone, mac) = (device(), device());
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let series = phone
        .store
        .create_recurring(&rent(account.id), date!(2026 - 11 - 15))
        .unwrap();
    // Untouched planned rows are not sent; one marked as paid is an edit, and is.
    let planned = phone.store.transactions_for_account(account.id).unwrap()[0].clone();
    phone.store.mark_happened(planned.id).unwrap();
    let rows: Vec<Row> = phone
        .store
        .unsent(usize::MAX)
        .unwrap()
        .into_iter()
        .filter(|row| row.id() != *series.id.as_uuid())
        .collect();
    assert!(rows.iter().any(|row| row.id() == *planned.id.as_uuid()));

    let refused = mac.store.apply_incoming(&rows).unwrap_err();

    let StoreError::Waiting { entity, reason } = refused else {
        panic!("expected a planned row to wait for its series, got {refused:?}");
    };
    assert_eq!(entity, "transaction");
    assert!(
        reason.ends_with("from another device points at a series this device does not have yet"),
        "{reason}"
    );
    assert!(mac.store.accounts().unwrap().is_empty());
}

#[test]
fn a_row_here_left_without_its_account_in_its_currency_is_named_as_this_devices() {
    // Nothing can change an account's currency yet; a newer copy from elsewhere could.
    let (phone, mac) = (device(), device());
    let account = phone.store.create_account(&wallet(0)).unwrap();
    send(&phone, &mac);
    let local = mac
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    let usd = Currency::parse("USD").unwrap();
    let mut changed = phone.store.account(account.id).unwrap();
    changed.currency = usd;
    changed.opening_balance = Money::new(0, usd);
    changed.sync.updated_at += Duration::minutes(1);

    let refused = mac
        .store
        .apply_incoming(&[Row::Account(changed)])
        .unwrap_err();

    // No other device's changes will mend it: a conflict.
    let StoreError::Conflict { entity, reason } = refused else {
        panic!("expected a conflict naming the row here, got {refused:?}");
    };
    assert_eq!(entity, "transaction");
    assert_eq!(
        reason,
        format!(
            "{}, already on this device, points at an account that another device's copy has \
             put in another currency",
            local.id
        )
    );
    assert_eq!(mac.store.account(account.id).unwrap().currency, ghs());
}

#[test]
fn a_row_from_another_device_in_another_currency_than_its_account_is_a_conflict() {
    let (phone, mac) = (device(), device());
    let account = phone.store.create_account(&wallet(0)).unwrap();
    phone
        .store
        .record_transaction(&spend(account.id, 500))
        .unwrap();
    send(&phone, &mac);
    let usd = Currency::parse("USD").unwrap();
    let mut row = phone.store.transactions_for_account(account.id).unwrap()[0].clone();
    row.id = Uuid::now_v7().into();
    row.amount = Money::new(500, usd);

    let refused = mac
        .store
        .apply_incoming(&[Row::Transaction(row.clone())])
        .unwrap_err();

    let StoreError::Conflict { entity, reason } = refused else {
        panic!("expected a conflict, the account being here, got {refused:?}");
    };
    assert_eq!(entity, "transaction");
    assert_eq!(
        reason,
        format!(
            "{} from another device is in another currency than its account here",
            row.id
        )
    );
}

#[test]
fn two_devices_limiting_the_same_spending_over_overlapping_dates_are_refused_naming_both() {
    let (phone, mac) = (device(), device());
    // Every device seeds its own on first open; untouched starters do not travel.
    for device in [&phone, &mac] {
        device.store.seed_categories().unwrap();
    }
    send(&phone, &mac);
    let food = expense_categories(&phone.store)[0].id;
    let limit = |store: &Store, today| {
        store
            .create_budget(
                &NewBudget {
                    category_id: Some(food),
                    period: BudgetPeriod::Weekly,
                    cap: cedis(50_000),
                    warn_at_bps: DEFAULT_WARN_BPS,
                },
                today,
            )
            .unwrap()
    };
    // Weekly limits start the day they are set, so the two start on different days and
    // the schema's one-per-start index does not see them.
    let on_phone = limit(&phone.store, date!(2026 - 12 - 01));
    let on_mac = limit(&mac.store, date!(2026 - 12 - 03));
    let revision = mac.store.revision();
    let rows = phone.store.unsent(usize::MAX).unwrap();

    let refused = mac.store.apply_incoming(&rows).unwrap_err();

    let StoreError::Conflict { entity, reason } = refused else {
        panic!("expected a conflict naming both budgets, got {refused:?}");
    };
    assert_eq!(entity, "budget");
    assert!(reason.contains(&on_phone.id.to_string()), "{reason}");
    assert!(reason.contains(&on_mac.id.to_string()), "{reason}");
    assert_eq!(mac.store.budgets().unwrap(), vec![on_mac]);
    assert_eq!(mac.store.revision(), revision);
}

#[test]
fn budgets_on_the_same_spending_in_two_currencies_both_arrive() {
    let (phone, mac) = (device(), device());
    // Every device seeds its own on first open; untouched starters do not travel.
    for device in [&phone, &mac] {
        device.store.seed_categories().unwrap();
    }
    send(&phone, &mac);
    let food = expense_categories(&phone.store)[0].id;
    let weekly = NewBudget {
        category_id: Some(food),
        period: BudgetPeriod::Weekly,
        cap: cedis(50_000),
        warn_at_bps: DEFAULT_WARN_BPS,
    };
    let on_phone = phone
        .store
        .create_budget(&weekly, date!(2026 - 12 - 01))
        .unwrap();
    // A dollar limit on the same spending is a separate budget by design.
    let on_mac = mac
        .store
        .create_budget(
            &NewBudget {
                cap: Money::new(5_000, Currency::parse("USD").unwrap()),
                ..weekly.clone()
            },
            date!(2026 - 12 - 03),
        )
        .unwrap();

    send(&phone, &mac);

    let mut held = mac.store.budgets().unwrap();
    held.sort_by_key(|budget| budget.sync.created_at);
    assert_eq!(held, vec![on_phone, on_mac]);
}

#[test]
fn a_budget_the_batch_also_removes_is_no_overlap() {
    let (phone, mac) = (device(), device());
    // Every device seeds its own on first open; untouched starters do not travel.
    for device in [&phone, &mac] {
        device.store.seed_categories().unwrap();
    }
    send(&phone, &mac);
    let food = expense_categories(&phone.store)[0].id;
    let weekly = NewBudget {
        category_id: Some(food),
        period: BudgetPeriod::Weekly,
        cap: cedis(50_000),
        warn_at_bps: DEFAULT_WARN_BPS,
    };
    let on_phone = phone
        .store
        .create_budget(&weekly, date!(2026 - 12 - 01))
        .unwrap();
    let set = phone.store.unsent(usize::MAX).unwrap();
    phone.clock.advance(Duration::minutes(1));
    phone.store.delete_budget(on_phone.id).unwrap();
    let removed = phone.store.unsent(usize::MAX).unwrap();
    let on_mac = mac
        .store
        .create_budget(&weekly, date!(2026 - 12 - 03))
        .unwrap();
    // Both copies in one batch, the live one first.
    let both: Vec<Row> = set.into_iter().chain(removed).collect();

    mac.store.apply_incoming(&both).unwrap();

    assert_eq!(mac.store.budgets().unwrap(), vec![on_mac]);
}

/// A monthly food limit set on 15 November, on `store`.
fn november_limit(store: &Store) -> mt_core::model::Budget {
    let food = expense_categories(store)[0].id;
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
        .unwrap()
}

#[test]
fn a_limit_changed_from_a_later_month_arrives_as_the_old_one_ended_and_the_new_one() {
    for batch in [usize::MAX, 1] {
        let (phone, mac) = (device(), device());
        // Every device seeds its own on first open; untouched starters do not travel.
        for device in [&phone, &mac] {
            device.store.seed_categories().unwrap();
        }
        let limit = november_limit(&phone.store);
        send(&phone, &mac);
        phone.clock.advance(Duration::days(20));
        // In December: November keeps its limit, ended, and a new one runs from December.
        let successor = phone
            .store
            .change_budget(
                limit.id,
                cedis(80_000),
                DEFAULT_WARN_BPS,
                date!(2026 - 12 - 05),
            )
            .unwrap();

        // In one batch, or a row at a time.
        loop {
            let rows = phone.store.unsent(batch).unwrap();
            if rows.is_empty() {
                break;
            }
            mac.store.apply_incoming(&rows).unwrap();
            phone.store.mark_sent(&rows).unwrap();
        }

        assert_eq!(
            mac.store.budgets().unwrap(),
            phone.store.budgets().unwrap(),
            "batch of {batch}"
        );
        assert!(mac.store.budgets().unwrap().contains(&successor));
    }
}

#[test]
fn two_overlapping_limits_arriving_together_are_a_conflict() {
    let (phone, mac) = (device(), device());
    // Every device seeds its own on first open; untouched starters do not travel.
    for device in [&phone, &mac] {
        device.store.seed_categories().unwrap();
    }
    let limit = november_limit(&phone.store);
    let mut rows = phone.store.unsent(usize::MAX).unwrap();
    let twin_id = Uuid::now_v7();
    rows.push(Row::Budget(mt_core::model::Budget {
        id: twin_id.into(),
        starts_on: date!(2026 - 11 - 08),
        ..limit.clone()
    }));

    let refused = mac.store.apply_incoming(&rows).unwrap_err();

    let StoreError::Conflict { entity, reason } = refused else {
        panic!("expected a conflict, got {refused:?}");
    };
    assert_eq!(entity, "budget");
    assert!(
        reason.contains(&limit.id.to_string()) && reason.contains(&twin_id.to_string()),
        "{reason}"
    );
    assert!(
        mac.store.budgets().unwrap().is_empty(),
        "nothing in the batch is written"
    );
}

#[test]
fn an_older_copy_of_a_limit_kept_out_is_no_conflict() {
    // The phone edits November's limit in place; the Mac, later and in December, ends it
    // and starts a new one. The phone's older copy reaches the Mac and is kept out.
    let (phone, mac) = (device(), device());
    // Every device seeds its own on first open; untouched starters do not travel.
    for device in [&phone, &mac] {
        device.store.seed_categories().unwrap();
    }
    let limit = november_limit(&phone.store);
    send(&phone, &mac);
    phone.clock.advance(Duration::minutes(1));
    phone
        .store
        .change_budget(
            limit.id,
            cedis(60_000),
            DEFAULT_WARN_BPS,
            date!(2026 - 11 - 20),
        )
        .unwrap();
    mac.clock.advance(Duration::minutes(2));
    mac.store
        .change_budget(
            limit.id,
            cedis(80_000),
            DEFAULT_WARN_BPS,
            date!(2026 - 12 - 05),
        )
        .unwrap();

    let applied = send(&phone, &mac);
    assert_eq!(applied.kept, 1);
    send(&mac, &phone);

    let mut on_phone = phone.store.budgets().unwrap();
    let mut on_mac = mac.store.budgets().unwrap();
    on_phone.sort_by_key(|budget| budget.starts_on);
    on_mac.sort_by_key(|budget| budget.starts_on);
    assert_eq!(on_phone, on_mac);
    assert_eq!(on_mac.len(), 2);
    assert_eq!(on_mac[0].ends_on, Some(date!(2026 - 11 - 30)));
}

#[test]
fn a_limit_ended_on_one_device_and_edited_later_on_the_other_is_a_conflict_for_a_person() {
    // The phone ends November's limit and starts December's; the Mac, later but still in
    // November, edits the old one in place, leaving it open. Both stand on the Mac, and
    // they overlap: no device's changes will settle that.
    let (phone, mac) = (device(), device());
    // Every device seeds its own on first open; untouched starters do not travel.
    for device in [&phone, &mac] {
        device.store.seed_categories().unwrap();
    }
    let limit = november_limit(&phone.store);
    send(&phone, &mac);
    phone.clock.advance(Duration::minutes(1));
    let successor = phone
        .store
        .change_budget(
            limit.id,
            cedis(80_000),
            DEFAULT_WARN_BPS,
            date!(2026 - 12 - 05),
        )
        .unwrap();
    mac.clock.advance(Duration::minutes(2));
    mac.store
        .change_budget(
            limit.id,
            cedis(60_000),
            DEFAULT_WARN_BPS,
            date!(2026 - 11 - 20),
        )
        .unwrap();
    let before = mac.store.budgets().unwrap();

    let refused = mac
        .store
        .apply_incoming(&phone.store.unsent(usize::MAX).unwrap())
        .unwrap_err();

    let StoreError::Conflict { entity, reason } = refused else {
        panic!("expected a conflict, got {refused:?}");
    };
    assert_eq!(entity, "budget");
    assert!(
        reason.contains(&successor.id.to_string()) && reason.contains(&limit.id.to_string()),
        "{reason}"
    );
    assert_eq!(mac.store.budgets().unwrap(), before);
}
