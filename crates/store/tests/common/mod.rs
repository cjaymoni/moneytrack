//! What the store's tests all need: a key, a fixed clock, and a database in a temp dir.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use mt_core::enums::{AccountKind, Direction, TxSource, TxStatus};
use mt_core::ids::AccountId;
use mt_core::money::{Currency, Money};
use mt_store::{Clock, NewAccount, NewTransaction, Store};
use tempfile::TempDir;
use time::OffsetDateTime;
use time::macros::datetime;

/// A key of the right length. A test key, in a test, against a temp file — and still not a
/// constant anyone could mistake for a default: 32 bytes of counting.
pub fn key() -> Vec<u8> {
    (0u8..32).collect()
}

/// A different key of the right length.
pub fn other_key() -> Vec<u8> {
    (32u8..64).collect()
}

/// The instant every test hangs off, so expected values can be read by hand.
pub const NOW: OffsetDateTime = datetime!(2026-11-15 09:00:00 UTC);

/// A clock the test moves.
#[derive(Debug)]
pub struct FixedClock(Mutex<OffsetDateTime>);

impl FixedClock {
    pub fn at(instant: OffsetDateTime) -> Arc<Self> {
        Arc::new(Self(Mutex::new(instant)))
    }

    /// Moves the clock forward, so a second write is distinguishable from the first.
    pub fn advance(&self, by: time::Duration) {
        let mut now = self.0.lock().unwrap();
        *now += by;
    }
}

impl Clock for FixedClock {
    fn now(&self) -> OffsetDateTime {
        *self.0.lock().unwrap()
    }
}

/// A store in its own temp directory. The directory is returned too: dropping it deletes
/// the database, so a test that lets it go early is testing against a deleted file.
pub fn store() -> (Store, TempDir) {
    let clock = FixedClock::at(NOW);
    let directory = TempDir::new().unwrap();
    let store = Store::open_with(&ledger_file(&directory), &key(), clock).unwrap();
    (store, directory)
}

/// Where [`store`] keeps its database inside the directory.
pub fn ledger_file(directory: &TempDir) -> std::path::PathBuf {
    directory.path().join("ledger.db")
}

/// A raw connection to a store's file, unlocked with the test key, for what the store
/// cannot write itself yet: rules, deletions and rows from other devices, which will
/// arrive by sync. Close the [`Store`] first and reopen it after, so it reads fresh.
pub fn raw_connection(directory: &TempDir) -> rusqlite::Connection {
    let connection = rusqlite::Connection::open(ledger_file(directory)).unwrap();
    let hex: String = key().iter().map(|byte| format!("{byte:02x}")).collect();
    connection
        .execute_batch(&format!("PRAGMA key = \"x'{hex}'\";"))
        .unwrap();
    connection
}

/// Takes a file this build wrote back to `revision` (2 to 5), as a build of that revision
/// left it, for the tests of the steps that bring a file forward. Revision 6 added the shared
/// ledger table, revision 5 the sync positions table, revision 4 the count column and its
/// index; revision 3 changed no table.
pub fn as_revision(connection: &rusqlite::Connection, revision: i64) {
    assert!(
        matches!(revision, 2..=5),
        "only revisions 2 to 5 can be made this way"
    );
    connection
        .execute_batch("DROP TABLE shared_ledger;")
        .unwrap();
    if revision < 5 {
        connection
            .execute_batch("DROP TABLE sync_positions;")
            .unwrap();
    }
    if revision < 4 {
        connection
            .execute_batch(
                "DROP INDEX transactions_counts;
                 ALTER TABLE transactions DROP COLUMN counted_minor;",
            )
            .unwrap();
    }
    connection
        .execute_batch(&format!("PRAGMA user_version = {revision};"))
        .unwrap();
}

/// Runs `sql` straight against the file under `store`, and hands back the store reopened.
pub fn change_directly(store: Store, directory: &TempDir, sql: &str) -> Store {
    drop(store);
    raw_connection(directory).execute_batch(sql).unwrap();
    Store::open_with(&ledger_file(directory), &key(), FixedClock::at(NOW)).unwrap()
}

/// The cedi, which every test here is denominated in.
pub fn ghs() -> Currency {
    Currency::parse("GHS").unwrap()
}

/// An amount in cedi minor units.
pub fn cedis(minor: i64) -> Money {
    Money::new(minor, ghs())
}

/// A mobile money wallet with a known opening balance.
pub fn wallet(opening_minor: i64) -> NewAccount {
    NewAccount {
        name: "Wallet".to_owned(),
        kind: AccountKind::Momo,
        currency: ghs(),
        opening_balance: cedis(opening_minor),
    }
}

/// A confirmed row, booked at [`NOW`].
pub fn spend(account_id: AccountId, minor: i64) -> NewTransaction {
    NewTransaction {
        account_id,
        direction: Direction::Out,
        amount: cedis(minor),
        booked_at: NOW,
        category_id: None,
        label: "Trotro".to_owned(),
        counterparty: None,
        note: None,
        status: TxStatus::Confirmed,
        source: TxSource::Manual,
    }
}
