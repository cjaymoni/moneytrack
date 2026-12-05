//! Which of two copies of a row is the newer, decided the same way on every device.

use core::cmp::Ordering;

use mt_core::ids::DeviceId;
use mt_core::model::SyncMeta;
use time::OffsetDateTime;

/// When a copy of a row was written, and by which device.
///
/// Ordered by time, then by device id. Two devices can write the same row in the same
/// microsecond; the device id settles it, arbitrarily but identically everywhere, so no
/// pair of versions is ever equal unless it is the same write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    /// The row's `updated_at`, UTC.
    pub updated_at: OffsetDateTime,
    /// The device that wrote it.
    pub device_id: DeviceId,
}

impl Version {
    /// The version a row's sync columns record.
    #[must_use]
    pub const fn of(sync: &SyncMeta) -> Self {
        Self {
            updated_at: sync.updated_at,
            device_id: sync.device_id,
        }
    }
}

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
