//! Which of two copies of a row is the newer, decided the same way on every device.

use core::cmp::Ordering;

use mt_core::ids::DeviceId;
use mt_core::model::SyncMeta;
use time::OffsetDateTime;

/// When a copy of a row was written, and by which device.
///
/// Ordered by time, then by device id, so two devices that wrote the same row in the same
/// millisecond are settled arbitrarily but identically everywhere. Two versions are equal
/// only for the same write because the store stamps every edit at least a millisecond after
/// the version it replaces (`crates/store/tests/versions.rs`).
///
/// Times are kept to the millisecond, the resolution the store keeps: a copy that arrives
/// with finer digits is the same write as the one stored, not a newer one.
///
/// Open for the sync to close: a backup restored onto the same phone keeps its device id
/// but puts rows back at their older stamps. An edit made after that, on a clock behind
/// one the phone had already sent, could land on that sent stamp exactly. A new device id
/// per restore, or stamping past the backup's latest write, would close it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    updated_at: OffsetDateTime,
    device_id: DeviceId,
}

impl Version {
    /// A version written at `updated_at` by `device_id`, the time cut to the millisecond.
    #[must_use]
    pub fn new(updated_at: OffsetDateTime, device_id: DeviceId) -> Self {
        let millisecond = updated_at.nanosecond() / NANOS_PER_MILLI * NANOS_PER_MILLI;
        Self {
            // Cannot fail: the cut value is below a second's worth of nanoseconds.
            updated_at: updated_at
                .replace_nanosecond(millisecond)
                .unwrap_or(updated_at),
            device_id,
        }
    }

    /// The version a row's sync columns record.
    #[must_use]
    pub fn of(sync: &SyncMeta) -> Self {
        Self::new(sync.updated_at, sync.device_id)
    }

    /// When it was written, to the millisecond, UTC.
    #[must_use]
    pub const fn updated_at(&self) -> OffsetDateTime {
        self.updated_at
    }

    /// The device that wrote it.
    #[must_use]
    pub const fn device_id(&self) -> DeviceId {
        self.device_id
    }
}

const NANOS_PER_MILLI: u32 = 1_000_000;

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.updated_at
            .cmp(&other.updated_at)
            .then_with(|| self.device_id.cmp(&other.device_id))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// What this device has of a row that has just arrived from another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    /// The version of this device's copy.
    pub version: Version,
    /// Whether this device has changed it since it last sent its changes.
    pub is_unsent: bool,
}

/// What to do with a copy of a row that has arrived from another device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// This device has never had the row: write it.
    Insert,
    /// The arrived copy is newer: write it over this device's.
    ///
    /// `overwrites_unsent` is set when this device's copy held a change no other device
    /// has seen, which is now lost. Whether to show that is decided in phase C (see the
    /// open questions in `docs/PLAN.md`); the merge only reports it.
    Replace {
        /// This device's copy held a change not yet sent.
        overwrites_unsent: bool,
    },
    /// This device's copy is newer: keep it. If it is unsent it goes out on the next sync.
    Keep,
    /// The same write, seen again: nothing to do.
    Same,
}

/// Decides what to do with `arrived`, given what this device has of the same row.
#[must_use]
pub fn decide(local: Option<Local>, arrived: Version) -> Decision {
    let Some(local) = local else {
        return Decision::Insert;
    };
    match arrived.cmp(&local.version) {
        Ordering::Greater => Decision::Replace {
            overwrites_unsent: local.is_unsent,
        },
        Ordering::Less => Decision::Keep,
        Ordering::Equal => Decision::Same,
    }
}
