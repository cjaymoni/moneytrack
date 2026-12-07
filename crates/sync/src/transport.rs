//! Moving rows between a device's ledger and the shared folder of slots.
//!
//! A shared ledger lives in a folder of slots, one per device (`docs/PLAN.md`, "Transport").
//! A sync does two things. It pulls: every slot's log is read, and the entries this device
//! has not applied yet are applied, oldest first. Then it pushes: whatever this device
//! changed and has not sent is added to the log in its own slot, in one write.
//!
//! Its own slot is pulled too, from the top every time. Normally that applies nothing, since
//! everything in it came from here; after a restore from a backup it brings back what this
//! device sent after the backup was taken. Read whole each sync, an entry of its own that
//! could not be applied — waiting on a slot not yet read, or refused until a conflict is
//! settled elsewhere — is simply tried again next time, with nothing to remember.
//!
//! Its own slot may also be found emptied, rolled back to an older copy, or taken by another
//! device. Then this device starts a new log under a new epoch ([`crate::log::Epoch`]) and
//! sends everything it last wrote again, so nothing it sent is lost from the folder. Entries
//! of the old log it has not applied go into the new one as they were, first, so they stay
//! in the folder for the others and are still tried here. A reader
//! that finds a slot rolled back stops there with [`Stall::Rewound`] until its writer has
//! started again.
//!
//! Every slot is sealed under the ledger key ([`crate::seal`]) on its way out and opened on
//! its way in, so the folder only ever holds ciphertext.
//!
//! Both sides sit behind traits so the whole exchange is tested against real stores and a
//! folder in memory, with no Drive: [`Slots`] is the folder, [`Ledger`] is the store.
//!
//! A device whose own slot cannot be used — it will not open, will not decode, is too large,
//! or holds another device's log — still pulls every other slot, and pushes nothing: the
//! report says why in [`Report::blocked`]. Claiming another slot
//! ([`crate::claim::claim_slot`]) and [`Syncer::move_to`] is the way on.
//!
//! A [`Syncer`] remembers how far it has applied each slot, as a [`Position`]. Applying an
//! entry twice is harmless — every copy is settled by [`crate::version::decide`], and a copy
//! already held is left alone — so a device that loses its positions reads every log again
//! from the top and ends where it was. Positions are not only a saving, though: a reader
//! whose position runs ahead of a slot is how a rolled-back slot is caught. This device's
//! position in its own slot is the one exception: it is the last entry it wrote there, not
//! how far it read, and moves only when a push lands. A device with none saved starts a new
//! log, since it cannot tell whether its slot holds everything it sent.

use std::collections::{BTreeMap, BTreeSet};

use mt_core::ids::DeviceId;
use serde::{Deserialize, Serialize};

use crate::log::{DeviceLog, Entry, Epoch, LogError};
use crate::row::Row;
use crate::seal::{LedgerKey, SealError};

/// The most rows put into one entry. A device with more to send adds several entries in
/// one sync, all in one write of its slot.
pub const PUSH_BATCH: usize = 500;

/// The largest slot read or written, in bytes. A log grows with every entry and nothing
/// trims it yet (`docs/PLAN.md`, "Open questions"); this keeps a damaged or hostile slot
/// from being read into memory without end.
pub const MAX_SLOT_BYTES: usize = 32 * 1024 * 1024;

/// How far a device has applied one slot's log: through entry `through` of the log started
/// under `epoch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    /// Which start of the slot's log.
    pub epoch: Epoch,
    /// The last entry applied from it.
    pub through: u64,
}

/// One slot in the shared folder, named the way the folder names it (a Drive file id).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SlotId(String);

impl SlotId {
    /// A slot called `name` in the folder.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    /// Its name in the folder.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for SlotId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The shared folder: whole slots read and written as bytes.
pub trait Slots {
    /// Why the folder could not be reached or written.
    type Error: core::fmt::Display;

    /// What `slot` holds, or `None` while no device has written it.
    ///
    /// # Errors
    /// [`Self::Error`] when the folder cannot be read.
    fn read(&self, slot: &SlotId) -> Result<Option<Vec<u8>>, Self::Error>;

    /// Replaces what `slot` holds with `bytes`.
    ///
    /// # Errors
    /// [`Self::Error`] when the folder cannot be written; the slot then holds what it did.
    fn write(&self, slot: &SlotId, bytes: &[u8]) -> Result<(), Self::Error>;
}

/// Why a ledger would not apply a batch. In every case it wrote nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal<E> {
    /// A row points at one this device does not have yet, which another slot may bring.
    Waiting(E),
    /// Rows two devices made that cannot both stand. No other slot will settle it.
    Conflict(E),
    /// A row the model refuses: the device that wrote it should not have.
    Rejected(E),
    /// The ledger itself failed.
    Failed(E),
}

/// A device's ledger, as the sync sees it.
pub trait Ledger {
    /// What applying a batch did, passed back to the caller untouched.
    type Applied;
    /// Why the ledger failed.
    type Error: core::fmt::Display;

    /// This installation's id: the one its log is written under.
    fn device_id(&self) -> DeviceId;

    /// Up to `most` rows changed here and not yet sent, parents first.
    ///
    /// # Errors
    /// [`Self::Error`] when the ledger cannot be read.
    fn unsent(&self, most: usize) -> Result<Vec<Row>, Self::Error>;

    /// Marks `rows` as sent, except any edited again since they were read; returns how many
    /// were marked.
    ///
    /// # Errors
    /// [`Self::Error`] when the ledger cannot be written.
    fn mark_sent(&self, rows: &[Row]) -> Result<usize, Self::Error>;

    /// Marks unsent again every row whose last write was this device's, leaving each as it
    /// is, so the next [`Ledger::unsent`] returns them; returns how many.
    ///
    /// # Errors
    /// [`Self::Error`] when the ledger cannot be written.
    fn resend_own(&self) -> Result<usize, Self::Error>;

    /// Applies rows another device sent, all or none.
    ///
    /// # Errors
    /// A [`Refusal`] saying why nothing was written.
    fn apply_incoming(&self, rows: &[Row]) -> Result<Self::Applied, Refusal<Self::Error>>;

    /// Whether applying a batch changed anything here. This device's own entries, read again
    /// every sync, are reported only when they did. Every batch counts as a change unless a
    /// ledger says otherwise.
    fn changed(applied: &Self::Applied) -> bool {
        let _ = applied;
        true
    }
}

/// A sync that could not go on. Entries applied before it stay applied, and the
/// [`Syncer`]'s positions say so: save them even after an error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    /// A slot could not be read.
    #[error("could not read slot {slot}: {reason}")]
    Read {
        /// Which slot.
        slot: SlotId,
        /// What the folder said.
        reason: String,
    },
    /// This device's slot could not be written; what was not written stays unsent.
    #[error("could not write slot {slot}: {reason}")]
    Write {
        /// Which slot.
        slot: SlotId,
        /// What the folder said.
        reason: String,
    },
    /// This device's slot holds another device's log, so writing it would destroy that log.
    /// Claim another slot ([`crate::claim::claim_slot`]) and pass it to [`Syncer::move_to`].
    #[error("slot {slot} holds the log of device {owner}, not this device's")]
    SlotTaken {
        /// Which slot.
        slot: SlotId,
        /// The device whose log is there.
        owner: DeviceId,
    },
    /// This device's own log cannot be read back, or a new one could not be started.
    #[error("this device's log in slot {slot} cannot be used: {reason}")]
    OwnLog {
        /// Which slot.
        slot: SlotId,
        /// What is wrong with it.
        reason: LogError,
    },
    /// This device's slot does not open under the ledger key, or its log could not be
    /// sealed. Writing over it could destroy a log this device cannot read, so nothing is.
    #[error("this device's slot {slot} cannot be sealed or opened: {reason}")]
    OwnSeal {
        /// Which slot.
        slot: SlotId,
        /// What went wrong.
        reason: SealError,
    },
    /// This device's slot is, or would become, larger than [`MAX_SLOT_BYTES`]. Nothing was
    /// written and nothing marked sent. Nothing yet trims a log (`docs/PLAN.md`, "Open
    /// questions"), so a device whose whole history no longer fits one slot cannot push
    /// again until that exists; it still receives.
    #[error("slot {slot} would hold {bytes} bytes, more than the {MAX_SLOT_BYTES} allowed")]
    TooLarge {
        /// Which slot.
        slot: SlotId,
        /// How large it is or would be.
        bytes: usize,
    },
    /// The ledger failed.
    #[error("the ledger failed {operation}: {reason}")]
    Ledger {
        /// What the sync was doing.
        operation: &'static str,
        /// What the ledger said.
        reason: String,
    },
}

/// A slot whose log stopped part-way this sync, or could not be read at all. The other
/// slots carry on; this one is tried again from the same place next sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stall {
    /// Its next entry points at a row no slot has brought yet.
    Waiting {
        /// Which slot.
        slot: SlotId,
        /// Which row, and what it points at.
        reason: String,
    },
    /// Its next entry holds rows that cannot stand beside rows here. A person, or a merge
    /// rule still to come, settles it; until then another device's slot goes no further.
    /// This device's own slot goes on past it and tries the entry again every sync, so the
    /// same conflict is reported each time until it is settled: one standing state to show,
    /// not a new alert per sync.
    Conflict {
        /// Which slot.
        slot: SlotId,
        /// Which rows, and why.
        reason: String,
    },
    /// Its next entry holds a row the model refuses, or a row the slot's device did not
    /// write. As with a conflict, this device's own slot goes on past it and reports it each
    /// sync.
    Rejected {
        /// Which slot.
        slot: SlotId,
        /// What was refused.
        reason: String,
    },
    /// Its bytes are not a log.
    Unreadable {
        /// Which slot.
        slot: SlotId,
        /// What was wrong.
        reason: String,
    },
    /// Its log was written by a newer app: in a newer log format, or sealed in a newer
    /// sealing format.
    TooNew {
        /// Which slot.
        slot: SlotId,
        /// The format number found.
        format: u32,
    },
    /// It does not open under the ledger key in this slot: sealed under another ledger's
    /// key, altered in the folder, or copied in from another slot.
    Forged {
        /// Which slot.
        slot: SlotId,
    },
    /// Its log says this device wrote it, though this device writes another slot: two
    /// installations share one device id, as a phone restored from another's backup might.
    Clash {
        /// Which slot.
        slot: SlotId,
    },
    /// It holds fewer entries than this device has applied from the same log: an older copy
    /// was put back. Its writer starts a new log at its next sync, and this slot is read
    /// again from the top once it has. A writer that never syncs again — a phone lost or
    /// wiped — leaves its slot stalled here for good; what it sent before is already applied.
    Rewound {
        /// Which slot.
        slot: SlotId,
        /// The last entry this device applied from it.
        had: u64,
        /// The last entry it holds now.
        found: u64,
    },
    /// It is larger than [`MAX_SLOT_BYTES`] and was not read.
    TooLarge {
        /// Which slot.
        slot: SlotId,
        /// Its size.
        bytes: usize,
    },
}

/// What one sync did. A sync that returns `Ok` may still have pushed nothing or left slots
/// stalled: [`Report::is_complete`] says whether it did everything.
#[derive(Debug)]
#[must_use = "a sync can succeed and still push nothing; check `blocked` and `stalls`"]
pub struct Report<A> {
    /// Rows this device added to its log.
    pub pushed: usize,
    /// Why this device pushed nothing this sync: its own slot holds another device's log
    /// ([`SyncError::SlotTaken`]), does not open or decode ([`SyncError::OwnSeal`],
    /// [`SyncError::OwnLog`]), or is too large ([`SyncError::TooLarge`]). Everything else in
    /// the report happened. `None` when the slot was usable.
    pub blocked: Option<SyncError>,
    /// Whether this device started a new log in its slot this sync — its first, or after
    /// finding the slot emptied, put back to an older copy, or taken — sending again
    /// everything it last wrote.
    pub restarted: bool,
    /// What the ledger reported for each entry it applied, in the order applied. This
    /// device's own entries, read again every sync, are left out when they changed nothing
    /// ([`Ledger::changed`]).
    pub applied: Vec<A>,
    /// Slots that stopped part-way or could not be read.
    pub stalls: Vec<Stall>,
}

/// One device's side of a shared ledger: its own slot, everyone else's, and how far it has
/// applied each.
///
/// A device keeps one `Syncer`; [`Syncer::sync`] takes it mutably, so two syncs on one
/// device cannot run at once. They must not: each rewrites the device's slot from what it
/// read, and the second write would drop the first's entry after its rows were marked sent.
#[derive(Debug)]
pub struct Syncer {
    own: SlotId,
    others: Vec<SlotId>,
    positions: BTreeMap<SlotId, Position>,
    key: LedgerKey,
    must_restart: bool,
}

impl Syncer {
    /// A device writing `own`, reading every slot in `all` and its own, from the start, with
    /// every slot sealed under `key`.
    #[must_use]
    pub fn new(own: SlotId, all: impl IntoIterator<Item = SlotId>, key: LedgerKey) -> Self {
        Self::resume(own, all, BTreeMap::new(), key)
    }

    /// As [`Syncer::new`], carrying on from positions an earlier sync left in
    /// [`Syncer::positions`].
    #[must_use]
    pub fn resume(
        own: SlotId,
        all: impl IntoIterator<Item = SlotId>,
        positions: BTreeMap<SlotId, Position>,
        key: LedgerKey,
    ) -> Self {
        let others: BTreeSet<SlotId> = all.into_iter().filter(|slot| *slot != own).collect();
        Self {
            own,
            others: others.into_iter().collect(),
            positions,
            key,
            must_restart: false,
        }
    }

    /// How far each slot has been applied, this device's own included, to keep for the next
    /// sync. Save them after every sync, one that failed included. After a restore, which
    /// empties the saved positions, build the `Syncer` again from them rather than saving
    /// these back.
    #[must_use]
    pub const fn positions(&self) -> &BTreeMap<SlotId, Position> {
        &self.positions
    }

    /// The slot this device writes.
    #[must_use]
    pub const fn own_slot(&self) -> &SlotId {
        &self.own
    }

    /// Writes `slot` from now on, after [`SyncError::SlotTaken`] and a new claim. The slot
    /// left behind is read like any other, and the next sync starts a new log in `slot`,
    /// sending again everything this device last wrote.
    pub fn move_to(&mut self, slot: SlotId) {
        if slot == self.own {
            return;
        }
        let left = core::mem::replace(&mut self.own, slot);
        self.others.retain(|other| *other != self.own);
        if let Err(at) = self.others.binary_search(&left) {
            self.others.insert(at, left);
        }
        self.positions.remove(&self.own);
        self.must_restart = true;
    }

    /// Pulls every slot's unapplied entries, then pushes this device's unsent rows.
    ///
    /// When this device's own slot cannot be used, the other slots are still pulled and the
    /// report says why nothing was pushed, in [`Report::blocked`]: that is `Ok`, not an
    /// error, so check [`Report::is_complete`].
    ///
    /// # Errors
    /// [`SyncError`] when a slot cannot be read or written, the log to push cannot be sealed
    /// or is too large, or the ledger fails. A slot that cannot be applied is not an error;
    /// it is a [`Stall`] in the report. Entries applied before an error stay applied, and
    /// [`Syncer::positions`] counts them.
    pub fn sync<L: Ledger, S: Slots>(
        &mut self,
        ledger: &L,
        slots: &S,
    ) -> Result<Report<L::Applied>, SyncError> {
        let device = ledger.device_id();
        let own = match self.read_own(device, slots) {
            // The folder itself failed, not this device's slot: nothing else would read.
            Err(error @ SyncError::Read { .. }) => return Err(error),
            other => other,
        };
        let (mut logs, mut stalls) = self.read_others(device, slots)?;
        let own_log = match own {
            Ok(log) => log,
            Err(unusable) => {
                // Receiving does not depend on this device's slot, so one damaged or taken
                // slot does not cut the device off from everyone else.
                let logs = self.where_to_start(logs, &mut stalls);
                let pulled = self.pull(ledger, &logs, &mut stalls)?;
                return Ok(Report {
                    pushed: 0,
                    blocked: Some(unusable),
                    restarted: false,
                    applied: pulled.applied,
                    stalls,
                });
            }
        };
        let restart = self.must_restart || self.own_needs_restart(own_log.as_ref());
        // Kept until the new log is written, so a sync that fails before the write still
        // starts again next time rather than add to a log readers have already gone past.
        self.must_restart = restart;
        if let Some(log) = own_log.clone() {
            logs.push((self.own.clone(), log));
        }
        let logs = self.where_to_start(logs, &mut stalls);
        let Pulled {
            applied,
            own_unapplied,
        } = self.pull(ledger, &logs, &mut stalls)?;
        // A new log replaces the old one in the slot, and is built from this ledger. Rows the
        // old log holds that this device has not applied — waiting on a slot not read yet,
        // refused until a conflict is settled — are not in the ledger, so they go into the new
        // log first, as they were: still in the folder for the others, and still tried here,
        // since this device reads its own slot from the top every sync.
        let carried: Vec<Row> = match (&own_log, restart) {
            (Some(log), true) => log
                .entries_after(0)
                .filter(|entry| own_unapplied.contains(&entry.seq))
                .flat_map(|entry| entry.rows.iter().cloned())
                .collect(),
            _ => Vec::new(),
        };
        let pushed = self.push(ledger, slots, own_log.clone(), restart, carried)?;
        Ok(Report {
            pushed,
            blocked: None,
            restarted: restart,
            applied,
            stalls,
        })
    }

    /// This device's log as its slot holds it, or `None` for an empty slot.
    fn read_own<S: Slots>(
        &self,
        device: DeviceId,
        slots: &S,
    ) -> Result<Option<DeviceLog>, SyncError> {
        let Some(sealed) = read(slots, &self.own)? else {
            return Ok(None);
        };
        if sealed.len() > MAX_SLOT_BYTES {
            return Err(SyncError::TooLarge {
                slot: self.own.clone(),
                bytes: sealed.len(),
            });
        }
        let bytes = self
            .key
            .open(&self.own, &sealed)
            .map_err(|reason| SyncError::OwnSeal {
                slot: self.own.clone(),
                reason,
            })?;
        let log = DeviceLog::decode(&bytes).map_err(|reason| SyncError::OwnLog {
            slot: self.own.clone(),
            reason,
        })?;
        if log.device_id() != device {
            return Err(SyncError::SlotTaken {
                slot: self.own.clone(),
                owner: log.device_id(),
            });
        }
        Ok(Some(log))
    }

    /// Whether this device's slot may not hold everything it last wrote there: emptied, put
    /// back to an older copy, holding a log this device did not leave, or with no saved
    /// position to tell — the first sync after a claim or a restore. An empty slot always
    /// counts, so a device writing its slot for the first time sends everything.
    fn own_needs_restart(&self, log: Option<&DeviceLog>) -> bool {
        let Some(log) = log else {
            return true;
        };
        self.positions
            .get(&self.own)
            .is_none_or(|known| known.epoch != log.epoch() || log.last_seq() < known.through)
    }

    /// The logs to pull, each with the entry to start after. A slot whose log is a new
    /// start is read from the top; one rolled back is stalled. This device's own is always
    /// read from the top, and its position left as it is: only a push moves it, so a sync
    /// that fails after reading a rolled-back own slot still finds the rollback next time.
    fn where_to_start(&mut self, logs: Logs, stalls: &mut Vec<Stall>) -> Vec<Pending> {
        let mut usable = Vec::with_capacity(logs.len());
        for (slot, log) in logs {
            if slot == self.own {
                usable.push(Pending {
                    slot,
                    log,
                    after: 0,
                });
                continue;
            }
            let after = match self.positions.get(&slot) {
                Some(known) if known.epoch == log.epoch() && log.last_seq() >= known.through => {
                    known.through
                }
                Some(known) if known.epoch == log.epoch() => {
                    stalls.push(Stall::Rewound {
                        slot,
                        had: known.through,
                        found: log.last_seq(),
                    });
                    continue;
                }
                _ => {
                    let fresh = Position {
                        epoch: log.epoch(),
                        through: 0,
                    };
                    self.positions.insert(slot.clone(), fresh);
                    0
                }
            };
            usable.push(Pending { slot, log, after });
        }
        usable
    }

    /// Applies what each log holds past this device's position in it.
    ///
    /// Another slot stops at an entry refused outright, and waits at one pointing at a row
    /// not here yet. This device's own slot goes on past both: every entry in it is this
    /// device's write, the later ones as much its own as the earlier, and each is tried.
    ///
    /// Goes round the slots until a pass applies nothing, so a slot waiting on a row another
    /// slot brings is applied in the same sync once that slot has been.
    fn pull<L: Ledger>(
        &mut self,
        ledger: &L,
        logs: &[Pending],
        stalls: &mut Vec<Stall>,
    ) -> Result<Pulled<L::Applied>, SyncError> {
        let mut applied = Vec::new();
        let mut waiting: BTreeMap<SlotId, String> = BTreeMap::new();
        let mut stopped: BTreeSet<SlotId> = BTreeSet::new();
        let mut reached: BTreeMap<&SlotId, u64> = logs
            .iter()
            .map(|pending| (&pending.slot, pending.after))
            .collect();
        // This device's own entries settled this sync, applied or refused.
        let mut own_settled: BTreeSet<u64> = BTreeSet::new();
        let mut own_unapplied: BTreeSet<u64> = BTreeSet::new();
        loop {
            let mut progressed = false;
            for Pending { slot, log, .. } in logs {
                if *slot == self.own {
                    let own_wait = self.pull_own(
                        ledger,
                        log,
                        &mut own_settled,
                        &mut own_unapplied,
                        &mut applied,
                        stalls,
                        &mut progressed,
                    )?;
                    match own_wait {
                        Some(reason) => waiting.insert(slot.clone(), reason),
                        None => waiting.remove(slot),
                    };
                    continue;
                }
                if stopped.contains(slot) {
                    continue;
                }
                let from = reached.get(slot).copied().unwrap_or(0);
                for entry in log.entries_after(from) {
                    match apply(ledger, log, entry)? {
                        Ok(done) => {
                            applied.push(done);
                            reached.insert(slot, entry.seq);
                            self.positions.insert(
                                slot.clone(),
                                Position {
                                    epoch: log.epoch(),
                                    through: entry.seq,
                                },
                            );
                            waiting.remove(slot);
                            progressed = true;
                        }
                        Err(Refusal::Waiting(reason)) => {
                            waiting.insert(slot.clone(), reason);
                            break;
                        }
                        Err(refusal) => {
                            stalls.push(refused_stall(slot, refusal));
                            stopped.insert(slot.clone());
                            break;
                        }
                    }
                }
            }
            if !progressed || waiting.is_empty() {
                break;
            }
        }
        stalls.extend(
            waiting
                .into_iter()
                .map(|(slot, reason)| Stall::Waiting { slot, reason }),
        );
        Ok(Pulled {
            applied,
            own_unapplied,
        })
    }

    /// One pass over this device's own log: tries every entry not settled yet this sync.
    /// Returns why one still waits, if one does; refusals go into `stalls` once each.
    #[allow(clippy::too_many_arguments)]
    fn pull_own<L: Ledger>(
        &self,
        ledger: &L,
        log: &DeviceLog,
        settled: &mut BTreeSet<u64>,
        unapplied: &mut BTreeSet<u64>,
        applied: &mut Vec<L::Applied>,
        stalls: &mut Vec<Stall>,
        progressed: &mut bool,
    ) -> Result<Option<String>, SyncError> {
        let mut first_wait = None;
        // Entries this device wrote and still holds are applied every sync, to no effect;
        // only those that changed something are reported.
        for entry in log.entries_after(0) {
            if settled.contains(&entry.seq) {
                continue;
            }
            match apply(ledger, log, entry)? {
                Ok(done) => {
                    if L::changed(&done) {
                        applied.push(done);
                    }
                    settled.insert(entry.seq);
                    unapplied.remove(&entry.seq);
                    *progressed = true;
                }
                Err(Refusal::Waiting(reason)) => {
                    unapplied.insert(entry.seq);
                    first_wait.get_or_insert(reason);
                }
                Err(refusal) => {
                    stalls.push(refused_stall(&self.own, refusal));
                    settled.insert(entry.seq);
                    unapplied.insert(entry.seq);
                }
            }
        }
        Ok(first_wait)
    }

    /// Adds this device's unsent rows to its log, an entry per [`PUSH_BATCH`], in one write,
    /// marking them sent only once it has landed. When `restart`, everything this device
    /// last wrote goes into a new log under a new epoch, after `carried` — rows of the old log
    /// this device could not apply — and the log is written even with nothing in it so
    /// readers see the new start.
    fn push<L: Ledger, S: Slots>(
        &mut self,
        ledger: &L,
        slots: &S,
        own_log: Option<DeviceLog>,
        restart: bool,
        carried: Vec<Row>,
    ) -> Result<usize, SyncError> {
        let mut log = match own_log {
            Some(log) if !restart => log,
            _ => {
                ledger.resend_own().map_err(|error| {
                    ledger_failed("marking this device's rows to resend", &error)
                })?;
                let epoch = Epoch::random().map_err(|reason| SyncError::OwnLog {
                    slot: self.own.clone(),
                    reason,
                })?;
                DeviceLog::new(ledger.device_id(), epoch)
            }
        };
        let rows = ledger
            .unsent(usize::MAX)
            .map_err(|error| ledger_failed("reading unsent rows", &error))?;
        if rows.is_empty() && !restart {
            return Ok(0);
        }
        // Carried rows go first: each is settled by last write wins wherever it lands, so a
        // newer unsent copy of the same row after it still wins.
        for batch in carried.chunks(PUSH_BATCH).chain(rows.chunks(PUSH_BATCH)) {
            log.append(batch.to_vec());
        }
        let sealed = self.sealed(&log)?;
        slots
            .write(&self.own, &sealed)
            .map_err(|error| SyncError::Write {
                slot: self.own.clone(),
                reason: error.to_string(),
            })?;
        self.must_restart = false;
        self.positions.insert(
            self.own.clone(),
            Position {
                epoch: log.epoch(),
                through: log.last_seq(),
            },
        );
        ledger
            .mark_sent(&rows)
            .map_err(|error| ledger_failed("marking rows sent", &error))?;
        Ok(carried.len().saturating_add(rows.len()))
    }

    /// `log` sealed for this device's slot, refused if too large to write.
    fn sealed(&self, log: &DeviceLog) -> Result<Vec<u8>, SyncError> {
        let bytes = log.encode().map_err(|reason| SyncError::OwnLog {
            slot: self.own.clone(),
            reason,
        })?;
        let sealed = self
            .key
            .seal(&self.own, &bytes)
            .map_err(|reason| SyncError::OwnSeal {
                slot: self.own.clone(),
                reason,
            })?;
        if sealed.len() > MAX_SLOT_BYTES {
            return Err(SyncError::TooLarge {
                slot: self.own.clone(),
                bytes: sealed.len(),
            });
        }
        Ok(sealed)
    }

    /// Every other slot's log, and a stall for each that cannot be used. Empty slots are
    /// left out: no device has claimed them.
    fn read_others<S: Slots>(
        &self,
        device: DeviceId,
        slots: &S,
    ) -> Result<(Logs, Vec<Stall>), SyncError> {
        let mut logs = Vec::new();
        let mut stalls = Vec::new();
        for slot in &self.others {
            let Some(sealed) = read(slots, slot)? else {
                continue;
            };
            if sealed.len() > MAX_SLOT_BYTES {
                stalls.push(Stall::TooLarge {
                    slot: slot.clone(),
                    bytes: sealed.len(),
                });
                continue;
            }
            let bytes = match self.key.open(slot, &sealed) {
                Ok(bytes) => bytes,
                Err(refused) => {
                    stalls.push(unopened(slot, refused));
                    continue;
                }
            };
            match DeviceLog::decode(&bytes) {
                Ok(log) if log.device_id() == device => {
                    stalls.push(Stall::Clash { slot: slot.clone() });
                }
                Ok(log) => logs.push((slot.clone(), log)),
                Err(LogError::TooNew { format }) => stalls.push(Stall::TooNew {
                    slot: slot.clone(),
                    format,
                }),
                Err(error) => stalls.push(Stall::Unreadable {
                    slot: slot.clone(),
                    reason: error.to_string(),
                }),
            }
        }
        Ok((logs, stalls))
    }
}

impl<A> Report<A> {
    /// Whether the sync did everything: pushed what it had, and applied every slot to its
    /// end. A screen saying "synced" should ask this, not only whether the sync returned
    /// `Ok`.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.blocked.is_none() && self.stalls.is_empty()
    }
}

impl<E> Refusal<E> {
    /// The same refusal with its error turned into another.
    pub fn map<F>(self, change: impl FnOnce(E) -> F) -> Refusal<F> {
        match self {
            Self::Waiting(error) => Refusal::Waiting(change(error)),
            Self::Conflict(error) => Refusal::Conflict(change(error)),
            Self::Rejected(error) => Refusal::Rejected(change(error)),
            Self::Failed(error) => Refusal::Failed(change(error)),
        }
    }
}

/// Why `rows` cannot have come from `log`'s device, if one of them was last written by
/// another. Every write a device sends carries its own id, so a row with another is a copy
/// of someone else's write passed off as this device's, and is refused before the ledger
/// sees it.
fn foreign_row(log: &DeviceLog, rows: &[Row]) -> Option<String> {
    rows.iter()
        .find(|row| row.sync().device_id != log.device_id())
        .map(|row| {
            format!(
                "row {} was last written by device {}, not by device {} whose log holds it",
                row.id(),
                row.sync().device_id,
                log.device_id()
            )
        })
}

/// What a slot that would not open is reported as.
fn unopened(slot: &SlotId, refused: SealError) -> Stall {
    let slot = slot.clone();
    match refused {
        SealError::Forged => Stall::Forged { slot },
        SealError::UnknownFormat { format } => Stall::TooNew {
            slot,
            format: u32::from(format),
        },
        other => Stall::Unreadable {
            slot,
            reason: other.to_string(),
        },
    }
}

/// Logs read from slots, each with the slot it was read from.
type Logs = Vec<(SlotId, DeviceLog)>;

/// What a pull did.
struct Pulled<A> {
    /// What the ledger reported for each entry applied, in order.
    applied: Vec<A>,
    /// Entries of this device's own log not applied here, by number: waiting or refused.
    own_unapplied: BTreeSet<u64>,
}

/// Why an entry would not apply, short of the ledger failing: a refusal the sync handles.
/// [`Refusal::Failed`] never comes back here; it is the error.
type Outcome<A> = Result<A, Refusal<String>>;

/// Applies `entry` of `log`, refusing first a row the log's device did not write.
///
/// # Errors
/// [`SyncError::Ledger`] when the ledger itself fails.
fn apply<L: Ledger>(
    ledger: &L,
    log: &DeviceLog,
    entry: &Entry,
) -> Result<Outcome<L::Applied>, SyncError> {
    let outcome = match foreign_row(log, &entry.rows) {
        Some(reason) => Err(Refusal::Rejected(reason)),
        None => ledger
            .apply_incoming(&entry.rows)
            .map_err(|refusal| refusal.map(|error| error.to_string())),
    };
    match outcome {
        Err(Refusal::Failed(reason)) => Err(SyncError::Ledger {
            operation: "applying another device's rows",
            reason,
        }),
        other => Ok(other),
    }
}

/// The stall for an entry refused outright. Only a conflict or a rejection reaches here;
/// the other arm keeps the match whole.
fn refused_stall(slot: &SlotId, refusal: Refusal<String>) -> Stall {
    let slot = slot.clone();
    match refusal {
        Refusal::Conflict(reason) => Stall::Conflict { slot, reason },
        Refusal::Rejected(reason) | Refusal::Waiting(reason) | Refusal::Failed(reason) => {
            Stall::Rejected { slot, reason }
        }
    }
}

/// A log to pull from, and the last of its entries already applied here.
struct Pending {
    slot: SlotId,
    log: DeviceLog,
    after: u64,
}

fn read<S: Slots>(slots: &S, slot: &SlotId) -> Result<Option<Vec<u8>>, SyncError> {
    slots.read(slot).map_err(|error| SyncError::Read {
        slot: slot.clone(),
        reason: error.to_string(),
    })
}

fn ledger_failed(operation: &'static str, error: &impl core::fmt::Display) -> SyncError {
    SyncError::Ledger {
        operation,
        reason: error.to_string(),
    }
}
