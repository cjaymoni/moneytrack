//! A device's log: everything one device has sent, in the order it sent it.
//!
//! Each device of a shared ledger owns one slot in the shared folder and is the only one to
//! write it (`docs/PLAN.md`, "Transport"). What it keeps there is its log: a numbered list of
//! entries, each one batch of rows it sent. The other devices read it and apply the entries
//! after the last one they applied. Drive cannot append to a file, so the log is rewritten
//! whole each time an entry is added; at a ledger's size that is small.
//!
//! Each log carries an epoch, a random id drawn when the log was started. A device whose own
//! slot was emptied, rolled back to an older copy, or taken by another device starts a new
//! log under a new epoch and sends everything it last wrote again
//! ([`crate::transport::Syncer`]). A reader that finds a new epoch reads that slot again
//! from the top; one that finds the epoch it knows with fewer entries than it has applied
//! knows the slot was rolled back and says so, rather than skipping what comes next.
//!
//! The log is plain data here. Encrypting it under the ledger key is a layer over these
//! bytes, kept apart so the format can be tested on its own.

use mt_core::ids::DeviceId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::row::Row;

/// The log format this build writes and the newest it reads.
///
/// A log in a newer format came from a device running a newer app: this one says so rather
/// than guess at it.
pub const LOG_FORMAT: u32 = 1;

/// Why bytes read from a slot are not a log this build can use.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LogError {
    /// Not a log at all, or one whose entries are out of order.
    #[error("the log cannot be read: {reason}")]
    Unreadable {
        /// What was wrong.
        reason: String,
    },
    /// The OS gave no randomness for a new epoch.
    #[error("no randomness from the OS: {reason}")]
    Randomness {
        /// What the OS said.
        reason: String,
    },
    /// Written by a newer app, in a format this one does not know.
    #[error("the log is in format {format}; this app reads up to {LOG_FORMAT}")]
    TooNew {
        /// The format it says it is in.
        format: u32,
    },
}

/// Which start of a device's log this is: drawn at random when the log is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Epoch(Uuid);

impl Epoch {
    /// A new epoch, for a log being started.
    ///
    /// # Errors
    /// [`LogError::Randomness`] if the OS gives no random bytes.
    pub fn random() -> Result<Self, LogError> {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).map_err(|error| LogError::Randomness {
            reason: error.to_string(),
        })?;
        Ok(Self(uuid::Builder::from_random_bytes(bytes).into_uuid()))
    }

    /// An epoch as [`Epoch::to_string`] wrote it.
    ///
    /// # Errors
    /// [`uuid::Error`] for text that is not one.
    pub fn parse(text: &str) -> Result<Self, uuid::Error> {
        Uuid::parse_str(text).map(Self)
    }
}

impl core::fmt::Display for Epoch {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Display::fmt(&self.0, f)
    }
}

/// One batch of rows a device sent, with its place in that device's log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Its number in the log: 1 for the first, one more for each after.
    pub seq: u64,
    /// The rows, parents before the rows that point at them, as the device read them out.
    pub rows: Vec<Row>,
}

/// Everything one device has sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceLog {
    format: u32,
    device_id: DeviceId,
    epoch: Epoch,
    entries: Vec<Entry>,
}

/// Just enough of a log to see its format before reading the rest, so a newer log is
/// reported as newer rather than as unreadable.
#[derive(Deserialize)]
struct Header {
    format: u32,
}

impl DeviceLog {
    /// An empty log for `device_id`, started under `epoch`.
    #[must_use]
    pub const fn new(device_id: DeviceId, epoch: Epoch) -> Self {
        Self {
            format: LOG_FORMAT,
            device_id,
            epoch,
            entries: Vec::new(),
        }
    }

    /// Reads a log from the bytes a slot holds.
    ///
    /// # Errors
    /// [`LogError::TooNew`] for a format newer than [`LOG_FORMAT`]; [`LogError::Unreadable`]
    /// for anything that is not a log, or whose entries are not numbered 1, 2, 3 and on.
    pub fn decode(bytes: &[u8]) -> Result<Self, LogError> {
        let header: Header = serde_json::from_slice(bytes).map_err(unreadable)?;
        if header.format > LOG_FORMAT {
            return Err(LogError::TooNew {
                format: header.format,
            });
        }
        let log: Self = serde_json::from_slice(bytes).map_err(unreadable)?;
        log.check_numbering()?;
        Ok(log)
    }

    /// The bytes to write to the slot.
    ///
    /// # Errors
    /// [`LogError::Unreadable`] if a row will not serialize, which a row read from the
    /// store never does.
    pub fn encode(&self) -> Result<Vec<u8>, LogError> {
        serde_json::to_vec(self).map_err(unreadable)
    }

    /// The device that writes this log.
    #[must_use]
    pub const fn device_id(&self) -> DeviceId {
        self.device_id
    }

    /// The start of the log this is.
    #[must_use]
    pub const fn epoch(&self) -> Epoch {
        self.epoch
    }

    /// The number of the last entry, or 0 for an empty log.
    #[must_use]
    pub fn last_seq(&self) -> u64 {
        self.entries.last().map_or(0, |entry| entry.seq)
    }

    /// Adds `rows` as the next entry and returns its number.
    pub fn append(&mut self, rows: Vec<Row>) -> u64 {
        let seq = self.last_seq().saturating_add(1);
        self.entries.push(Entry { seq, rows });
        seq
    }

    /// The entries after number `seq`, oldest first: what a reader that has applied up to
    /// `seq` still has to apply.
    pub fn entries_after(&self, seq: u64) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(move |entry| entry.seq > seq)
    }

    fn check_numbering(&self) -> Result<(), LogError> {
        let mut expected = 1_u64;
        for entry in &self.entries {
            if entry.seq != expected {
                return Err(LogError::Unreadable {
                    reason: format!("entry {} where entry {expected} should be", entry.seq),
                });
            }
            expected = expected.saturating_add(1);
        }
        Ok(())
    }
}

fn unreadable(error: serde_json::Error) -> LogError {
    LogError::Unreadable {
        reason: error.to_string(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use mt_core::enums::AccountKind;
    use mt_core::ids::AccountId;
    use mt_core::model::{Account, SyncMeta};
    use mt_core::money::{Currency, Money};
    use time::macros::datetime;
    use uuid::Uuid;

    use super::*;

    const DEVICE: DeviceId = DeviceId::from_uuid(Uuid::from_u128(7));

    fn fresh() -> DeviceLog {
        DeviceLog::new(DEVICE, Epoch::random().unwrap())
    }

    fn wallet(n: u128, name: &str) -> Row {
        let ghs = Currency::parse("GHS").unwrap();
        let at = datetime!(2026-12-06 10:00:00.123 UTC);
        Row::Account(Account {
            id: AccountId::from_uuid(Uuid::from_u128(n)),
            name: name.to_owned(),
            kind: AccountKind::Momo,
            currency: ghs,
            opening_balance: Money::new(12_345, ghs),
            archived_at: None,
            sort_order: 0,
            sync: SyncMeta {
                created_at: at,
                updated_at: at,
                deleted_at: None,
                device_id: DEVICE,
            },
        })
    }

    #[test]
    fn entries_are_numbered_from_one_and_survive_a_round_trip() {
        let mut log = fresh();
        assert_eq!(log.append(vec![wallet(1, "MoMo")]), 1);
        assert_eq!(
            log.append(vec![wallet(2, "Cash · ₵"), wallet(1, "MoMo wallet")]),
            2
        );

        let read = DeviceLog::decode(&log.encode().unwrap()).unwrap();

        assert_eq!(read, log);
        assert_eq!(read.device_id(), DEVICE);
        assert_eq!(read.last_seq(), 2);
    }

    #[test]
    fn a_reader_gets_only_what_it_has_not_applied() {
        let mut log = fresh();
        log.append(vec![wallet(1, "a")]);
        log.append(vec![wallet(2, "b")]);
        log.append(vec![wallet(3, "c")]);

        let seqs = |after| {
            log.entries_after(after)
                .map(|entry| entry.seq)
                .collect::<Vec<_>>()
        };

        assert_eq!(seqs(0), [1, 2, 3]);
        assert_eq!(seqs(2), [3]);
        assert!(seqs(3).is_empty());
        assert!(seqs(9).is_empty());
    }

    #[test]
    fn an_empty_log_has_nothing_to_apply() {
        let log = DeviceLog::decode(&fresh().encode().unwrap()).unwrap();
        assert_eq!(log.last_seq(), 0);
        assert_eq!(log.entries_after(0).count(), 0);
    }

    #[test]
    fn rows_are_written_under_their_table() {
        let mut log = fresh();
        log.append(vec![wallet(1, "MoMo")]);
        let json: serde_json::Value = serde_json::from_slice(&log.encode().unwrap()).unwrap();

        assert_eq!(json["format"], LOG_FORMAT);
        assert_eq!(json["entries"][0]["rows"][0]["table"], "account");
        assert_eq!(json["entries"][0]["rows"][0]["row"]["name"], "MoMo");
    }

    #[test]
    fn every_log_started_has_its_own_epoch_and_keeps_it() {
        let (one, two) = (fresh(), fresh());
        assert_ne!(one.epoch(), two.epoch());
        let read = DeviceLog::decode(&one.encode().unwrap()).unwrap();
        assert_eq!(read.epoch(), one.epoch());
        assert_eq!(Epoch::parse(&one.epoch().to_string()).unwrap(), one.epoch());
    }

    #[test]
    fn a_newer_format_is_named_not_guessed_at() {
        let newer = br#"{"format": 2, "device_id": "x", "something": "new"}"#;
        assert_eq!(
            DeviceLog::decode(newer),
            Err(LogError::TooNew { format: 2 })
        );
    }

    #[test]
    fn bytes_that_are_not_a_log_are_unreadable() {
        for bytes in [&b""[..], b"not json", b"{}", br#"{"format": 1}"#] {
            assert!(
                matches!(DeviceLog::decode(bytes), Err(LogError::Unreadable { .. })),
                "{:?}",
                String::from_utf8_lossy(bytes)
            );
        }
    }

    #[test]
    fn entries_out_of_order_are_unreadable() {
        let mut log = fresh();
        log.append(vec![wallet(1, "a")]);
        log.append(vec![wallet(2, "b")]);
        log.entries.swap(0, 1);

        let error = DeviceLog::decode(&log.encode().unwrap()).unwrap_err();
        assert_eq!(
            error,
            LogError::Unreadable {
                reason: "entry 2 where entry 1 should be".to_owned()
            }
        );
    }
}
