//! A series' planned rows: the same on every device, never sent until someone edits one,
//! and the rows written before that renamed to match.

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

use common::{FixedClock, NOW, as_revision, cedis, key, ledger_file, raw_connection, wallet};
use mt_core::enums::{Direction, RecurrenceFreq};
use mt_core::ids::NO_DEVICE;
use mt_core::ids::{AccountId, RecurringId};
use mt_core::model::{RecurringRule, Transaction};
use mt_core::recurrence::planned_row_id;
use mt_core::zone::{Zone, series_zone};
use mt_store::{NewRecurring, Store};
use mt_sync::row::Row;
use tempfile::TempDir;
use time::macros::date;
use time::{Date, Duration};
use uuid::Uuid;

/// The day the series is set up, and the day its devices top up.
const TODAY: Date = date!(2026 - 11 - 15);

struct Device {
    store: Store,
    clock: Arc<FixedClock>,
    _directory: TempDir,
}

fn device() -> Device {
    let clock = FixedClock::at(NOW);
    let directory = TempDir::new().unwrap();
    let store = Store::open_with(&ledger_file(&directory), &key(), clock.clone()).unwrap();
    Device {
        store,
        clock,
        _directory: directory,
    }
}

fn send(from: &Device, to: &Device) {
    let rows = from.store.unsent(usize::MAX).unwrap();
    to.store.apply_incoming(&rows).unwrap();
    from.store.mark_sent(&rows).unwrap();
}

fn rent(account_id: AccountId) -> NewRecurring {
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

/// A phone with a rent series, and a Mac that has the account and the series but has not
/// topped it up.
fn phone_and_mac() -> (Device, Device, AccountId, RecurringRule) {
    let (phone, mac) = (device(), device());
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let series = phone
        .store
        .create_recurring(&rent(account.id), TODAY)
        .unwrap();
    send(&phone, &mac);
    (phone, mac, account.id, series)
}

fn planned(device: &Device, account: AccountId) -> Vec<Transaction> {
    device.store.transactions_for_account(account).unwrap()
}

#[test]
fn untouched_planned_rows_are_not_sent() {
    let phone = device();
    let account = phone.store.create_account(&wallet(0)).unwrap();
    let series = phone
        .store
        .create_recurring(&rent(account.id), TODAY)
        .unwrap();
    assert!(!planned(&phone, account.id).is_empty());

    let sent: Vec<Uuid> = phone
        .store
        .unsent(usize::MAX)
        .unwrap()
        .iter()
        .map(Row::id)
        .collect();

    assert_eq!(sent, vec![*account.id.as_uuid(), *series.id.as_uuid()]);
}

#[test]
fn two_devices_topping_up_one_series_hold_the_same_rows() {
    let (phone, mac, account, series) = phone_and_mac();
    assert!(planned(&mac, account).is_empty(), "the rows were not sent");
    mac.clock.advance(Duration::days(3));

    mac.store.top_up(TODAY + Duration::days(3)).unwrap();

    let on_phone = planned(&phone, account);
    assert_eq!(planned(&mac, account), on_phone);
    let first = &on_phone[0];
    assert_eq!(first.id, planned_row_id(series.id, date!(2026 - 12 - 01)));
    assert_eq!(first.sync.updated_at, series.sync.created_at);
    assert_eq!(first.sync.device_id, NO_DEVICE);
    assert!(mac.store.unsent(usize::MAX).unwrap().is_empty());
}

#[test]
fn an_edit_wins_over_a_copy_the_other_device_generated_later() {
    let (phone, mac, account, _series) = phone_and_mac();
    phone.clock.advance(Duration::minutes(1));
    let first = planned(&phone, account)[0].clone();
    let paid = phone.store.mark_happened(first.id).unwrap();
    // The Mac tops up a day later by its clock: its untouched copy is still older.
    mac.clock.advance(Duration::days(1));
    mac.store.top_up(TODAY + Duration::days(1)).unwrap();

    send(&phone, &mac);

    assert_eq!(planned(&mac, account), planned(&phone, account));
    assert!(planned(&mac, account).contains(&paid));
}

#[test]
fn a_planned_row_deleted_on_one_device_stays_deleted_whichever_happens_first() {
    for deletion_arrives_first in [true, false] {
        let (phone, mac, account, _series) = phone_and_mac();
        phone.clock.advance(Duration::minutes(1));
        let first = planned(&phone, account)[0].clone();
        phone.store.delete_transaction(first.id).unwrap();

        if deletion_arrives_first {
            send(&phone, &mac);
            mac.store.top_up(TODAY).unwrap();
        } else {
            mac.store.top_up(TODAY).unwrap();
            send(&phone, &mac);
        }

        let on_mac = planned(&mac, account);
        assert!(
            on_mac.iter().all(|row| row.id != first.id),
            "deletion first: {deletion_arrives_first}"
        );
        assert_eq!(on_mac, planned(&phone, account));
    }
}

#[test]
fn stopping_a_series_on_one_device_clears_its_rows_on_the_other() {
    let (phone, mac, account, series) = phone_and_mac();
    mac.store.top_up(TODAY).unwrap();
    phone.clock.advance(Duration::minutes(1));

    phone.store.stop_recurring(series.id).unwrap();
    send(&phone, &mac);

    assert!(planned(&phone, account).is_empty());
    assert!(planned(&mac, account).is_empty());
    assert!(mac.store.recurring_rules().unwrap().is_empty());
}

// ------------------------------------------------------------------ revision 3 -------------

/// One series row as stored, read raw.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stored {
    id: String,
    booked_at: i64,
    created_at: i64,
    updated_at: i64,
    deleted_at: Option<i64>,
    device_id: String,
    dirty: bool,
}

fn stored(directory: &TempDir) -> Vec<Stored> {
    let connection = raw_connection(directory);
    let mut statement = connection
        .prepare(
            "SELECT id, booked_at, created_at, updated_at, deleted_at, device_id, dirty
             FROM transactions WHERE recurring_id IS NOT NULL ORDER BY booked_at, deleted_at",
        )
        .unwrap();
    statement
        .query_map([], |row| {
            Ok(Stored {
                id: row.get(0)?,
                booked_at: row.get(1)?,
                created_at: row.get(2)?,
                updated_at: row.get(3)?,
                deleted_at: row.get(4)?,
                device_id: row.get(5)?,
                dirty: row.get(6)?,
            })
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn millis(at: time::OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos().div_euclid(1_000_000)).unwrap()
}

/// The name revision 3 gives a row of `series` booked at `booked_at` (milliseconds).
fn named(series: RecurringId, booked_at: i64) -> String {
    let at =
        time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(booked_at) * 1_000_000).unwrap();
    let zone = series_zone("Africa/Accra").unwrap();
    planned_row_id(series, zone.local_date(at)).to_string()
}

/// What the rows look like before revision 3, as a build before it wrote them.
struct Legacy {
    series: RecurringRule,
    device: String,
    /// The moment the old build wrote the rows: after the series was made.
    written: i64,
    /// Old id of each row, in date order.
    old: Vec<String>,
}

/// Rewrites a series' rows the way a build before revision 3 left them: random ids,
/// stamped when written, by this device, waiting to be sent. Then edits a few the way a
/// person would have, and marks the file as revision 2.
///
/// Row 0 edited, row 1 deleted, row 2 edited on a clock behind the series' creation, row 3
/// with a deleted copy on the same day, row 4 with an attachment. The rest untouched.
fn make_legacy(store: Store, directory: &TempDir, series: RecurringRule) -> Legacy {
    let device = store.device_id().to_string();
    drop(store);
    let connection = raw_connection(directory);
    let created = millis(series.sync.created_at);
    let written = created + 300_000;
    let current: Vec<String> = stored(directory).into_iter().map(|row| row.id).collect();
    let mut old = Vec::new();
    for id in &current {
        let random = Uuid::now_v7().to_string();
        connection
            .execute(
                "UPDATE transactions SET id = ?2, created_at = ?3, updated_at = ?3, device_id = ?4,
                     dirty = 1
                 WHERE id = ?1",
                rusqlite::params![id, random, written, device],
            )
            .unwrap();
        old.push(random);
    }
    connection
        .execute_batch(&format!(
            "UPDATE transactions SET updated_at = {edited} WHERE id = '{row0}';
             UPDATE transactions SET updated_at = {deleted}, deleted_at = {deleted} WHERE id = '{row1}';
             UPDATE transactions SET created_at = {before}, updated_at = {before_edit}
                 WHERE id = '{row2}';
             INSERT INTO transactions (id, account_id, direction, amount_minor, currency, booked_at,
                     category_id, label, counterparty, note, status, source, source_ref,
                     external_id, recurring_id, transfer_id, created_at, updated_at, deleted_at,
                     device_id, dirty)
                 SELECT '{copy}', account_id, direction, amount_minor, currency, booked_at,
                     category_id, label, counterparty, note, status, source, source_ref,
                     external_id, recurring_id, transfer_id, created_at, {deleted}, {deleted},
                     device_id, 1
                 FROM transactions WHERE id = '{row3}';
             INSERT INTO attachments (id, transaction_id, relative_path, media_type, byte_size,
                     sha256, created_at, updated_at, deleted_at, device_id)
                 VALUES ('{attachment}', '{row4}', 'receipts/rent.jpg', 'image/jpeg', 10,
                     '{hash}', {written}, {written}, NULL, '{device}');
             INSERT INTO inbox_items (id, source, received_at, fingerprint, direction,
                     amount_minor, currency, booked_at, label, status, transaction_id,
                     created_at, updated_at, device_id)
                 VALUES ('{accepted}', 'sms', {written}, 'fp-accepted', 'out', 150000, 'GHS',
                     {written}, 'Rent', 'accepted', '{row5}', {written}, {written}, '{device}');
             INSERT INTO inbox_items (id, source, received_at, fingerprint, direction,
                     amount_minor, currency, booked_at, label, status, duplicate_of,
                     created_at, updated_at, device_id)
                 VALUES ('{merged}', 'sms', {written}, 'fp-merged', 'out', 150000, 'GHS',
                     {written}, 'Rent', 'merged', '{row6}', {written}, {written}, '{device}');",
            edited = written + 1_000,
            deleted = written + 2_000,
            before = created - 10_000,
            before_edit = created - 5_000,
            copy = Uuid::now_v7(),
            attachment = Uuid::now_v7(),
            accepted = Uuid::now_v7(),
            merged = Uuid::now_v7(),
            row5 = old[5],
            row6 = old[6],
            hash = "a".repeat(64),
            row0 = old[0],
            row1 = old[1],
            row2 = old[2],
            row3 = old[3],
            row4 = old[4],
        ))
        .unwrap();
    as_revision(&connection, 2);
    Legacy {
        series,
        device,
        written,
        old,
    }
}

/// A store with a rent series whose rows were written by a build before revision 3.
fn legacy_store() -> (TempDir, Legacy) {
    let (store, directory) = common::store();
    let account = store.create_account(&wallet(0)).unwrap();
    let series = store.create_recurring(&rent(account.id), TODAY).unwrap();
    let legacy = make_legacy(store, &directory, series);
    (directory, legacy)
}

/// Checks every row against what revision 3 promises.
fn assert_renamed(rows: &[Stored], legacy: &Legacy) {
    let series = legacy.series.id;
    let created = millis(legacy.series.sync.created_at);
    let by_id: HashMap<&str, &Stored> = rows.iter().map(|row| (row.id.as_str(), row)).collect();
    let live: Vec<&Stored> = rows.iter().filter(|row| row.deleted_at.is_none()).collect();
    let deleted_copy = rows
        .iter()
        .find(|row| row.deleted_at.is_some() && row.booked_at == live[2].booked_at)
        .expect("row 3's deleted copy is still there");

    // Every row is named by its series and date but the deleted copy, which keeps its own.
    for row in rows {
        if row.id == deleted_copy.id {
            assert!(
                legacy.old.iter().all(|old| *old != row.id),
                "the copy was not one of the rows"
            );
            assert_ne!(row.id, named(series, row.booked_at));
        } else {
            assert_eq!(row.id, named(series, row.booked_at), "{row:?}");
        }
    }
    let row = |index: usize| {
        let booked_at = rows
            .iter()
            .filter(|row| row.id != deleted_copy.id)
            .nth(index)
            .unwrap()
            .booked_at;
        by_id[named(series, booked_at).as_str()]
    };
    let device = legacy.device.as_str();
    // Row 0, edited: still this device's edit, still to be sent.
    assert_eq!(
        (row(0).updated_at, row(0).device_id.as_str(), row(0).dirty),
        (legacy.written + 1_000, device, true)
    );
    // Row 1, deleted: a deletion, still to be sent.
    assert_eq!(
        (row(1).deleted_at, row(1).dirty),
        (Some(legacy.written + 2_000), true)
    );
    // Row 2, edited on a clock behind the series: lifted just past an untouched copy.
    assert_eq!((row(2).updated_at, row(2).dirty), (created + 1, true));
    // The rest untouched: stamped as a top-up now would, by no device, not to be sent.
    for index in 3..rows.len() - 1 {
        let untouched = row(index);
        assert_eq!(
            (
                untouched.created_at,
                untouched.updated_at,
                untouched.device_id.as_str(),
                untouched.dirty
            ),
            (created, created, NO_DEVICE.to_string().as_str(), false),
            "row {index}"
        );
    }
}

#[test]
fn opening_a_file_from_before_revision_3_renames_its_planned_rows() {
    let (directory, legacy) = legacy_store();

    let store = Store::open_with(&ledger_file(&directory), &key(), FixedClock::at(NOW)).unwrap();

    let rows = stored(&directory);
    assert_renamed(&rows, &legacy);
    let connection = raw_connection(&directory);
    let attached: String = connection
        .query_row("SELECT transaction_id FROM attachments", [], |row| {
            row.get(0)
        })
        .unwrap();
    let fifth = rows
        .iter()
        .filter(|row| row.deleted_at.is_none())
        .nth(3)
        .unwrap();
    assert_eq!(
        attached,
        named(legacy.series.id, fifth.booked_at),
        "the attachment followed its row"
    );
    let (accepted, merged): (String, String) = connection
        .query_row(
            "SELECT (SELECT transaction_id FROM inbox_items WHERE status = 'accepted'),
                    (SELECT duplicate_of FROM inbox_items WHERE status = 'merged')",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    let live: Vec<&Stored> = rows.iter().filter(|row| row.deleted_at.is_none()).collect();
    assert_eq!(
        accepted,
        named(legacy.series.id, live[4].booked_at),
        "the accepted line followed"
    );
    assert_eq!(
        merged,
        named(legacy.series.id, live[5].booked_at),
        "the merged line followed"
    );
    let version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, mt_store::SCHEMA_VERSION);
    // Only the edits are left to send: rows 0, 1 and 2, the deleted copy, and the series.
    let unsent = store.unsent(usize::MAX).unwrap();
    assert_eq!(
        unsent
            .iter()
            .filter(|row| matches!(row, Row::Transaction(_)))
            .count(),
        4
    );
    // And a top-up now writes nothing new over them.
    assert_eq!(store.top_up(TODAY).unwrap().written, 0);
}

#[test]
fn a_backup_from_before_revision_3_is_renamed_as_it_is_restored() {
    const PASSPHRASE: &str = "correct horse battery staple";
    let (directory, legacy) = legacy_store();
    // Marked revision 3 so it opens without renaming, and a backup can be made of the old
    // rows; the backup is then taken back to the old revision it holds.
    raw_connection(&directory)
        .execute_batch("PRAGMA user_version = 3;")
        .unwrap();
    let store = Store::open_with(&ledger_file(&directory), &key(), FixedClock::at(NOW)).unwrap();
    let backup = directory.path().join("old.backup");
    store.back_up(&backup, PASSPHRASE).unwrap();
    let file = rusqlite::Connection::open(&backup).unwrap();
    file.pragma_update(None, "key", PASSPHRASE).unwrap();
    as_revision(&file, 2);
    drop(file);

    // Restored onto the ledger it came from, so the rows it had not sent stay its own
    // writes (onto another device they would become that device's: `tests/backup.rs`).
    store.restore(&backup, PASSPHRASE).unwrap();
    drop(store);

    assert_renamed(&stored(&directory), &legacy);
}
