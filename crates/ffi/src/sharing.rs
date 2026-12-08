//! The shared ledger, as the apps reach it: founding one in the person's Drive, inviting
//! another device, joining, leaving, and the sync.
//!
//! Drive is reached with an access token for the `drive.file` scope, which the app's own
//! Google sign-in hands over on every call that needs one; nothing here keeps it between
//! calls. Every call that reaches Drive is slow and runs on the blocking pool, as the
//! database's do.
//!
//! A sync claims this device's slot the first time it runs, and claims another when a
//! different device has taken over the one it had, so the apps never deal in slots.

use std::cell::RefCell;
use std::time::Duration;

use mt_drive::{DEFAULT_SLOT_COUNT, Drive, DriveError, NewFolder};
use mt_store::{Applied, SharedLedger, Store as DeviceStore, StoreError as DeviceError};
use mt_sync::claim::{CLAIM_SETTLE_SECONDS, ClaimError, claim_slot};
use mt_sync::invite::{FolderId, Invitation, InviteError};
use mt_sync::seal::LedgerKey;
use mt_sync::transport::{Report, SlotId, Slots, Stall, SyncError, Syncer};
use mt_sync::words::{self, WordsProblem};

use crate::store::{Store, hold};

#[cfg(test)]
mod tests;

/// Why a call on the shared ledger did not go through.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum ShareError {
    /// Google did not accept the access token, which has expired or been revoked: sign in
    /// again and retry.
    #[error("Google did not accept the sign-in; sign in again")]
    SignIn,
    /// This Google account cannot reach the file: it was not picked in Google's picker on
    /// this device, or its owner stopped sharing it.
    #[error("this Google account cannot reach file {id}")]
    NoAccess {
        /// The Drive file.
        id: String,
    },
    /// Drive has no file by that id that this account can reach. Drive answers the same for
    /// a deleted file and for one this app may not open — not picked in Google's picker on
    /// this device, or no longer shared — so picking the files again is the first thing to
    /// offer.
    #[error("Drive has no file {id} that this Google account can reach")]
    Missing {
        /// The Drive file.
        id: String,
    },
    /// Drive asked for fewer calls for a while: try again later.
    #[error("Drive is busy; try again in a little while")]
    Busy,
    /// The Drive holding the shared ledger is full; its owner must free space.
    #[error("the Google Drive holding the shared ledger is full")]
    DriveFull,
    /// Drive could not be reached, or the connection broke part way.
    #[error("could not reach Drive to {operation}: {reason}")]
    Offline {
        /// What was being done.
        operation: String,
        /// What failed.
        reason: String,
    },
    /// Drive answered in a way this app does not expect.
    #[error("Drive answered {status} when asked to {operation}")]
    Drive {
        /// What was being done.
        operation: String,
        /// The HTTP status.
        status: u16,
    },
    /// A slot is larger than any device writes, so it was not read. Every sync stops on it
    /// until the device that wrote it empties it.
    #[error("slot {id} is larger than any device writes, and was not read")]
    SlotTooLarge {
        /// The slot's Drive file.
        id: String,
    },
    /// Every slot of the shared ledger is taken by another device.
    #[error("every slot of the shared ledger is taken")]
    Full,
    /// The ledger's slots hold logs and none opens with the key this device holds: the
    /// invitation was for another ledger, or every other device runs a newer app.
    #[error("the shared ledger's slots do not open with this device's key: {reason}")]
    WrongKey {
        /// Why the first slot would not open.
        reason: String,
    },
    /// The call needs a shared ledger, and this device is in none.
    #[error("this device is in no shared ledger")]
    NotShared,
    /// This device is in a shared ledger already: leave it before founding or joining
    /// another.
    #[error("this device is already in a shared ledger; leave it first")]
    AlreadyShared,
    /// What was handed over is not an invitation, or it is damaged.
    #[error("not an invitation: {reason}")]
    NotInvitation {
        /// What is wrong with it.
        reason: String,
    },
    /// The invitation was made by a newer app.
    #[error("the invitation was made by a newer app, in format {format}")]
    InvitationTooNew {
        /// The format it is in.
        format: u32,
    },
    /// What was typed is not a passphrase the app made. Told before any slow work, so the
    /// form can say so at once.
    #[error("{}", passphrase_problem_text(*problem))]
    NotPassphrase {
        /// What is wrong with it.
        problem: PassphraseProblem,
    },
    /// The passphrase does not open the invitation, or the invitation was altered.
    #[error("the passphrase does not open this invitation")]
    WrongPassphrase,
    /// The ledger on this device failed.
    #[error("could not {operation}: {reason}")]
    Ledger {
        /// What was being done.
        operation: String,
        /// What the ledger said.
        reason: String,
    },
    /// Anything else that went wrong: a key that could not be made, a log that could not be
    /// sealed, a thread that failed.
    #[error("could not {operation}: {reason}")]
    Failed {
        /// What was being done.
        operation: String,
        /// What went wrong.
        reason: String,
    },
}

/// Why typed words are not an invitation passphrase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PassphraseProblem {
    /// Not the number of words a passphrase has.
    Count {
        /// How many were typed.
        words: u32,
        /// How many a passphrase has.
        expected: u32,
    },
    /// A word that is not on the app's list.
    Unknown {
        /// Which word, counted from 1.
        position: u32,
    },
    /// Longer than any passphrase.
    TooLong,
}

/// The shared ledger this device is in.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SharedLedgerDto {
    /// The Drive folder its slots are in.
    pub folder: String,
    /// How many slots it has: the most devices that can share it.
    pub slots: u32,
    /// The slots' Drive files, in order. The person joining picks every one of them in
    /// Google's Picker once, which is what lets this app reach them under `drive.file`.
    pub slot_ids: Vec<String>,
    /// The slot this device writes, once its first sync has claimed one.
    pub own_slot: Option<String>,
}

/// An invitation sealed under a passphrase, to send where others could copy it.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct SealedInvitationDto {
    /// The sealed bytes, safe to send or save.
    pub sealed: Vec<u8>,
    /// The words that open them. Show them to the person, to type on the other device;
    /// never save or send them.
    pub passphrase: String,
}

/// Never prints the passphrase, so a stray log line cannot carry it.
impl core::fmt::Debug for SealedInvitationDto {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SealedInvitationDto")
            .field("sealed", &format_args!("{} bytes", self.sealed.len()))
            .field("passphrase", &"…")
            .finish()
    }
}

/// What one sync did.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncReportDto {
    /// Rows this device sent.
    pub pushed: u32,
    /// Rows from other devices written here: new ones, and newer copies of rows this device
    /// had.
    pub received: u32,
    /// Rows changed on this device and not yet sent that a newer change from another device
    /// replaced.
    pub overwritten: u32,
    /// Whether this device started its log over and sent everything it wrote again: its
    /// first sync, a slot found emptied or put back, or a move to another slot.
    pub restarted: bool,
    /// Why this device sent nothing this sync, when it could not; it still received.
    pub blocked: Option<PushBlocked>,
    /// Other devices' slots that stopped part way or could not be read. Each is tried again
    /// from the same place next sync.
    pub stalls: Vec<SyncStall>,
}

/// Why this device sent nothing this sync.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PushBlocked {
    /// Another device writes this device's slot now, and no free slot could be claimed in
    /// its place.
    SlotTaken {
        /// The slot.
        slot: String,
    },
    /// This device's slot does not open or read as its log. Nothing was written over it, in
    /// case it holds something only another device can read.
    Unreadable {
        /// The slot.
        slot: String,
        /// What is wrong with it.
        reason: String,
    },
    /// This device's log no longer fits one slot. Nothing trims a log yet, so this device
    /// cannot send again until something does; it still receives.
    TooLarge {
        /// The slot.
        slot: String,
        /// How large the log is or would be, in bytes.
        bytes: u64,
    },
}

/// A slot whose log stopped part way this sync, or could not be read.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SyncStall {
    /// Its next change points at a row no device has sent yet.
    Waiting {
        /// The slot.
        slot: String,
        /// Which row, and what it points at.
        reason: String,
    },
    /// Its next change cannot stand beside rows here; a person settles it.
    Conflict {
        /// The slot.
        slot: String,
        /// Which rows, and why.
        reason: String,
    },
    /// Its next change holds a row the app refuses.
    Rejected {
        /// The slot.
        slot: String,
        /// What was refused.
        reason: String,
    },
    /// What it holds is not a log.
    Unreadable {
        /// The slot.
        slot: String,
        /// What was wrong.
        reason: String,
    },
    /// Its device runs a newer app.
    TooNew {
        /// The slot.
        slot: String,
        /// The format found.
        format: u32,
    },
    /// It does not open with the ledger's key: written for another ledger, or altered.
    Forged {
        /// The slot.
        slot: String,
    },
    /// Its log says this device wrote it: two installations share one device id.
    Clash {
        /// The slot.
        slot: String,
    },
    /// An older copy of it was put back. It is read again once its device writes it anew.
    Rewound {
        /// The slot.
        slot: String,
        /// The last change this device applied from it.
        had: u64,
        /// The last change it holds now.
        found: u64,
    },
    /// It is larger than any device writes, and was not read.
    TooLarge {
        /// The slot.
        slot: String,
        /// Its size in bytes.
        bytes: u64,
    },
}

/// How many words an invitation passphrase has, for the form to lay out.
#[uniffi::export]
#[must_use]
pub fn invitation_passphrase_words() -> u32 {
    count(words::WORDS)
}

#[uniffi::export(async_runtime = "tokio")]
impl Store {
    /// The shared ledger this device is in, or `None`.
    ///
    /// # Errors
    /// [`ShareError::Ledger`] if it cannot be read.
    pub async fn shared_ledger(&self) -> Result<Option<SharedLedgerDto>, ShareError> {
        let store = self.device();
        off_thread("read the shared ledger", move || described(&store)).await
    }

    /// Makes a new shared ledger in the Drive of the person signed in with `access_token`,
    /// and puts this device in it. Everything in this ledger goes to the shared one at the
    /// first sync.
    ///
    /// # Errors
    /// [`ShareError::AlreadyShared`] if this device is in one, before Drive is touched; the
    /// Drive variants as Drive answers; [`ShareError::Ledger`] if the ledger cannot be
    /// written. A folder made before a failure stays in Drive, unused.
    pub async fn found_shared_ledger(
        &self,
        access_token: String,
    ) -> Result<SharedLedgerDto, ShareError> {
        let store = self.device();
        let lock = self.sharing_lock();
        off_thread("found a shared ledger", move || {
            let _held = hold(&lock);
            found(&store, &Drive::new(&access_token)?)
        })
        .await
    }

    /// The invitation as text for a QR code, to scan on the other device. It holds the
    /// ledger's key in the clear: show it and never save or send it.
    ///
    /// # Errors
    /// [`ShareError::NotShared`], or [`ShareError::Ledger`] if the ledger cannot be read.
    pub async fn invitation_code(&self) -> Result<String, ShareError> {
        let store = self.device();
        off_thread("write the invitation", move || {
            let code = in_ledger(&store)?.invitation.to_code()?;
            Ok(code.as_str().to_owned())
        })
        .await
    }

    /// The invitation sealed under a passphrase made up for it, for when the other device
    /// cannot scan a code. Takes most of a second.
    ///
    /// # Errors
    /// [`ShareError::NotShared`]; [`ShareError::Ledger`] if the ledger cannot be read;
    /// [`ShareError::Failed`] if the phone gives no randomness.
    pub async fn seal_invitation(&self) -> Result<SealedInvitationDto, ShareError> {
        let store = self.device();
        off_thread("seal the invitation", move || {
            let sealed = in_ledger(&store)?.invitation.seal()?;
            Ok(SealedInvitationDto {
                sealed: sealed.bytes,
                passphrase: sealed.passphrase.as_str().to_owned(),
            })
        })
        .await
    }

    /// Joins the shared ledger whose invitation code is `code`, as scanned. Everything in
    /// this ledger goes to the shared one at the first sync, which also claims a slot.
    ///
    /// # Errors
    /// [`ShareError::AlreadyShared`]; [`ShareError::NotInvitation`] or
    /// [`ShareError::InvitationTooNew`] for a code that will not read;
    /// [`ShareError::Ledger`] if the ledger cannot be written.
    pub async fn join_shared_ledger(&self, code: String) -> Result<SharedLedgerDto, ShareError> {
        let store = self.device();
        let lock = self.sharing_lock();
        off_thread("join a shared ledger", move || {
            let invitation = Invitation::from_code(&code)?;
            let _held = hold(&lock);
            join(&store, &invitation)
        })
        .await
    }

    /// As [`Store::join_shared_ledger`], from a sealed invitation and the passphrase the
    /// person typed. Capitals and spacing do not matter. Takes most of a second.
    ///
    /// # Errors
    /// As [`Store::join_shared_ledger`]; [`ShareError::NotPassphrase`] at once for typed
    /// words that cannot be a passphrase; [`ShareError::WrongPassphrase`].
    pub async fn join_sealed_shared_ledger(
        &self,
        sealed: Vec<u8>,
        passphrase: String,
    ) -> Result<SharedLedgerDto, ShareError> {
        let store = self.device();
        let lock = self.sharing_lock();
        off_thread("join a shared ledger", move || {
            let invitation = Invitation::open(&sealed, &passphrase)?;
            let _held = hold(&lock);
            join(&store, &invitation)
        })
        .await
    }

    /// Leaves the shared ledger. The rows it brought stay here; nothing in Drive changes,
    /// and the other devices keep what this one sent. Leaving when in none does nothing.
    /// Waits for a sync that is running to finish.
    ///
    /// # Errors
    /// [`ShareError::Ledger`] if the ledger cannot be written. See
    /// `mt_store::Store::leave_shared_ledger` for the failures that come after the device
    /// has left.
    pub async fn leave_shared_ledger(&self) -> Result<(), ShareError> {
        let store = self.device();
        let lock = self.sharing_lock();
        off_thread("leave the shared ledger", move || {
            let _held = hold(&lock);
            store
                .leave_shared_ledger()
                .map_err(ledger("leave the shared ledger"))
        })
        .await
    }

    /// Shares the ledger's Drive folder with the Google account at `email`, who can then
    /// join with an invitation. Google emails them about it.
    ///
    /// # Errors
    /// [`ShareError::NotShared`]; the Drive variants as Drive answers, and
    /// [`ShareError::Failed`] for an address that cannot be one.
    pub async fn share_shared_ledger(
        &self,
        access_token: String,
        email: String,
    ) -> Result<(), ShareError> {
        let store = self.device();
        off_thread("share the shared ledger", move || {
            share(&store, &Drive::new(&access_token)?, &email)
        })
        .await
    }

    /// Sends this device's changes to the shared ledger and applies every other device's.
    /// The first sync claims a slot, which takes a few seconds more. Two syncs never run at
    /// once: a second waits for the first.
    ///
    /// # Errors
    /// [`ShareError::NotShared`]; [`ShareError::SignIn`] to sign in again; the other Drive
    /// variants as Drive answers; [`ShareError::Full`] or [`ShareError::WrongKey`] when no
    /// slot can be claimed; [`ShareError::Ledger`] if the ledger fails. Changes applied
    /// before a failure stay applied.
    pub async fn sync_shared_ledger(
        &self,
        access_token: String,
    ) -> Result<SyncReportDto, ShareError> {
        let store = self.device();
        let lock = self.sharing_lock();
        off_thread("sync the shared ledger", move || {
            let _held = hold(&lock);
            let settle = || std::thread::sleep(Duration::from_secs(CLAIM_SETTLE_SECONDS));
            sync(&store, &Drive::new(&access_token)?, settle)
        })
        .await
    }
}

/// Where a shared ledger's folder and slots live: Drive, or the tests' folder in memory.
pub(crate) trait Host: Slots<Error = DriveError> {
    /// Makes a folder holding `slots` empty slots.
    fn make_folder(&self, slots: usize) -> Result<NewFolder, DriveError>;

    /// Shares `folder` with the account at `email`.
    fn share(&self, folder: &FolderId, email: &str) -> Result<(), DriveError>;
}

impl Host for Drive {
    fn make_folder(&self, slots: usize) -> Result<NewFolder, DriveError> {
        Self::make_folder(self, slots)
    }

    fn share(&self, folder: &FolderId, email: &str) -> Result<(), DriveError> {
        Self::share(self, folder, email)
    }
}

/// A host whose last failure is kept. The sync and the claim report a failed read or write
/// as text; this keeps the error behind it, so an expired sign-in still reaches the app as
/// [`ShareError::SignIn`] and not as a message.
struct Watched<'a, H> {
    host: &'a H,
    failure: RefCell<Option<DriveError>>,
}

impl<'a, H: Host> Watched<'a, H> {
    const fn new(host: &'a H) -> Self {
        Self {
            host,
            failure: RefCell::new(None),
        }
    }

    fn noted<T>(&self, result: Result<T, DriveError>) -> Result<T, DriveError> {
        if let Err(error) = &result {
            *self.failure.borrow_mut() = Some(error.clone());
        }
        result
    }

    /// The Drive failure behind a read or write reported as text, or `otherwise` if none
    /// was kept.
    fn failure_or(&self, otherwise: ShareError) -> ShareError {
        self.failure
            .borrow_mut()
            .take()
            .map_or(otherwise, ShareError::from)
    }
}

impl<H: Host> Slots for Watched<'_, H> {
    type Error = DriveError;

    fn read(&self, slot: &SlotId) -> Result<Option<Vec<u8>>, DriveError> {
        self.noted(self.host.read(slot))
    }

    fn write(&self, slot: &SlotId, bytes: &[u8]) -> Result<(), DriveError> {
        self.noted(self.host.write(slot, bytes))
    }
}

/// The shared ledger this device is in, described.
pub(crate) fn described(store: &DeviceStore) -> Result<Option<SharedLedgerDto>, ShareError> {
    let shared = store
        .shared_ledger()
        .map_err(ledger("read the shared ledger"))?;
    Ok(shared.as_ref().map(shared_out))
}

/// Makes a folder in `host`, a key for it, and joins the ledger they make.
pub(crate) fn found<H: Host>(store: &DeviceStore, host: &H) -> Result<SharedLedgerDto, ShareError> {
    refuse_if_shared(store)?;
    let made = host.make_folder(DEFAULT_SLOT_COUNT)?;
    let key = LedgerKey::generate().map_err(|error| failed("make a ledger key", &error))?;
    let invitation = Invitation::new(made.folder, made.slots, key)?;
    join(store, &invitation)
}

/// Joins the ledger `invitation` names.
pub(crate) fn join(
    store: &DeviceStore,
    invitation: &Invitation,
) -> Result<SharedLedgerDto, ShareError> {
    refuse_if_shared(store)?;
    store
        .join_shared_ledger(invitation)
        .map_err(ledger("join the shared ledger"))?;
    described(store)?.ok_or_else(|| ShareError::Ledger {
        operation: "join the shared ledger".to_owned(),
        reason: "the ledger was joined and is not there".to_owned(),
    })
}

/// Shares the ledger's folder in `host` with the account at `email`.
pub(crate) fn share<H: Host>(store: &DeviceStore, host: &H, email: &str) -> Result<(), ShareError> {
    let shared = in_ledger(store)?;
    host.share(shared.invitation.folder(), email)?;
    Ok(())
}

/// One sync through `host`, claiming a slot first if this device has none, and another if
/// a different device has taken over its slot. `settle` waits out a claim.
pub(crate) fn sync<H: Host>(
    store: &DeviceStore,
    host: &H,
    mut settle: impl FnMut(),
) -> Result<SyncReportDto, ShareError> {
    let shared = in_ledger(store)?;
    let slots = Watched::new(host);
    let own = match &shared.own_slot {
        Some(slot) => slot.clone(),
        None => claim(store, &shared, &slots, &mut settle)?,
    };
    let positions = store
        .sync_positions()
        .map_err(ledger("read how far each slot was read"))?;
    let key = LedgerKey::from_bytes(shared.invitation.key().as_bytes())
        .map_err(|error| failed("read the ledger key", &error))?;
    let mut syncer = Syncer::resume(
        own,
        shared.invitation.slots().iter().cloned(),
        positions,
        key,
    );
    let first = sync_once(store, &mut syncer, &slots)?;
    if !matches!(first.blocked, Some(SyncError::SlotTaken { .. })) {
        return Ok(report_out(first));
    }
    // Another device writes this device's slot now: two phones restored from one backup, or
    // a slot emptied and claimed while this device was away. What this device sent is
    // gone from the folder, so it moves and sends everything again.
    let moved = match claim(store, &shared, &slots, &mut settle) {
        Ok(slot) => slot,
        Err(ShareError::Full) => return Ok(report_out(first)),
        Err(other) => return Err(other),
    };
    syncer.move_to(moved);
    let second = sync_once(store, &mut syncer, &slots)?;
    Ok(merged(first, second))
}

/// Claims a slot for this device and records it.
fn claim<H: Host>(
    store: &DeviceStore,
    shared: &SharedLedger,
    slots: &Watched<'_, H>,
    settle: &mut impl FnMut(),
) -> Result<SlotId, ShareError> {
    let slot = claim_slot(
        slots,
        shared.invitation.key(),
        store.device_id(),
        shared.invitation.slots(),
        settle,
    )
    .map_err(|error| claim_out(error, slots))?;
    store
        .set_own_slot(&slot)
        .map_err(ledger("record this device's slot"))?;
    Ok(slot)
}

/// Runs one sync and saves how far it read, whether it went through or not.
fn sync_once<H: Host>(
    store: &DeviceStore,
    syncer: &mut Syncer,
    slots: &Watched<'_, H>,
) -> Result<Report<Applied>, ShareError> {
    let outcome = syncer.sync(store, slots);
    let saved = store
        .save_sync_positions(syncer.positions())
        .map_err(ledger("save how far each slot was read"));
    match outcome {
        // The sync's own failure is the one to act on — a sign-in to renew, a Drive that is
        // down. Positions left unsaved beside it cost only a re-read: the entries are
        // applied again next sync and change nothing.
        Err(error) => Err(sync_out(error, slots)),
        Ok(report) => saved.map(|()| report),
    }
}

fn in_ledger(store: &DeviceStore) -> Result<SharedLedger, ShareError> {
    store
        .shared_ledger()
        .map_err(ledger("read the shared ledger"))?
        .ok_or(ShareError::NotShared)
}

fn refuse_if_shared(store: &DeviceStore) -> Result<(), ShareError> {
    match store.shared_ledger() {
        Ok(None) => Ok(()),
        Ok(Some(_)) => Err(ShareError::AlreadyShared),
        Err(error) => Err(ledger("read the shared ledger")(error)),
    }
}

fn shared_out(shared: &SharedLedger) -> SharedLedgerDto {
    SharedLedgerDto {
        folder: shared.invitation.folder().as_str().to_owned(),
        slots: count(shared.invitation.slots().len()),
        slot_ids: shared
            .invitation
            .slots()
            .iter()
            .map(|slot| slot.as_str().to_owned())
            .collect(),
        own_slot: shared
            .own_slot
            .as_ref()
            .map(|slot| slot.as_str().to_owned()),
    }
}

fn report_out(report: Report<Applied>) -> SyncReportDto {
    SyncReportDto {
        pushed: count(report.pushed),
        received: count(
            report
                .applied
                .iter()
                .map(|applied| applied.inserted.saturating_add(applied.replaced))
                .fold(0, usize::saturating_add),
        ),
        overwritten: count(
            report
                .applied
                .iter()
                .map(|applied| applied.overwritten.len())
                .fold(0, usize::saturating_add),
        ),
        restarted: report.restarted,
        blocked: report.blocked.map(blocked_out),
        stalls: report.stalls.into_iter().map(stall_out).collect(),
    }
}

/// A sync that moved slots part way: what the first pass received counts too, and the
/// second pass says where things stand.
fn merged(first: Report<Applied>, second: Report<Applied>) -> SyncReportDto {
    let first = report_out(first);
    let second = report_out(second);
    SyncReportDto {
        received: first.received.saturating_add(second.received),
        overwritten: first.overwritten.saturating_add(second.overwritten),
        ..second
    }
}

fn blocked_out(error: SyncError) -> PushBlocked {
    match error {
        SyncError::SlotTaken { slot, .. } => PushBlocked::SlotTaken {
            slot: slot.to_string(),
        },
        SyncError::TooLarge { slot, bytes } => PushBlocked::TooLarge {
            slot: slot.to_string(),
            bytes: wide(bytes),
        },
        SyncError::OwnLog { ref slot, .. }
        | SyncError::OwnSeal { ref slot, .. }
        | SyncError::Read { ref slot, .. }
        | SyncError::Write { ref slot, .. } => PushBlocked::Unreadable {
            slot: slot.to_string(),
            reason: error.to_string(),
        },
        // The sync never blocks on the ledger; it fails. Said as it is, if it ever does.
        SyncError::Ledger { .. } => PushBlocked::Unreadable {
            slot: String::new(),
            reason: error.to_string(),
        },
    }
}

fn stall_out(stall: Stall) -> SyncStall {
    match stall {
        Stall::Waiting { slot, reason } => SyncStall::Waiting {
            slot: slot.to_string(),
            reason,
        },
        Stall::Conflict { slot, reason } => SyncStall::Conflict {
            slot: slot.to_string(),
            reason,
        },
        Stall::Rejected { slot, reason } => SyncStall::Rejected {
            slot: slot.to_string(),
            reason,
        },
        Stall::Unreadable { slot, reason } => SyncStall::Unreadable {
            slot: slot.to_string(),
            reason,
        },
        Stall::TooNew { slot, format } => SyncStall::TooNew {
            slot: slot.to_string(),
            format,
        },
        Stall::Forged { slot } => SyncStall::Forged {
            slot: slot.to_string(),
        },
        Stall::Clash { slot } => SyncStall::Clash {
            slot: slot.to_string(),
        },
        Stall::Rewound { slot, had, found } => SyncStall::Rewound {
            slot: slot.to_string(),
            had,
            found,
        },
        Stall::TooLarge { slot, bytes } => SyncStall::TooLarge {
            slot: slot.to_string(),
            bytes: wide(bytes),
        },
    }
}

fn sync_out<H: Host>(error: SyncError, slots: &Watched<'_, H>) -> ShareError {
    match error {
        SyncError::Read { .. } | SyncError::Write { .. } => {
            slots.failure_or(failed("sync the shared ledger", &error))
        }
        SyncError::Ledger { .. } => ShareError::Ledger {
            operation: "sync the shared ledger".to_owned(),
            reason: error.to_string(),
        },
        SyncError::SlotTaken { .. }
        | SyncError::OwnLog { .. }
        | SyncError::OwnSeal { .. }
        | SyncError::TooLarge { .. } => failed("sync the shared ledger", &error),
    }
}

fn claim_out<H: Host>(error: ClaimError, slots: &Watched<'_, H>) -> ShareError {
    match error {
        ClaimError::Full => ShareError::Full,
        ClaimError::Unreadable { reason, .. } => ShareError::WrongKey { reason },
        ClaimError::Read { .. } | ClaimError::Write { .. } => {
            slots.failure_or(failed("claim a slot", &error))
        }
        ClaimError::Log { .. } | ClaimError::Seal { .. } => failed("claim a slot", &error),
    }
}

impl From<DriveError> for ShareError {
    fn from(error: DriveError) -> Self {
        match error {
            DriveError::SignIn => Self::SignIn,
            DriveError::NoAccess { id } => Self::NoAccess { id },
            DriveError::Missing { id } => Self::Missing { id },
            DriveError::Busy => Self::Busy,
            DriveError::StorageFull => Self::DriveFull,
            DriveError::TooLarge { id } => Self::SlotTooLarge { id },
            DriveError::Status { operation, status } => Self::Drive {
                operation: operation.to_owned(),
                status,
            },
            DriveError::Network { operation, reason } => Self::Offline {
                operation: operation.to_owned(),
                reason,
            },
            DriveError::Invalid { reason } => Self::Failed {
                operation: "reach Drive".to_owned(),
                reason,
            },
        }
    }
}

impl From<InviteError> for ShareError {
    fn from(error: InviteError) -> Self {
        match error {
            InviteError::Invalid { reason } => Self::NotInvitation { reason },
            InviteError::TooNew { format } => Self::InvitationTooNew { format },
            InviteError::Passphrase(problem) => Self::NotPassphrase {
                problem: problem_out(problem),
            },
            InviteError::WrongPassphrase => Self::WrongPassphrase,
            InviteError::TooCostly | InviteError::Key(_) => Self::NotInvitation {
                reason: error.to_string(),
            },
            InviteError::Randomness { .. } => failed("seal the invitation", &error),
        }
    }
}

fn problem_out(problem: WordsProblem) -> PassphraseProblem {
    match problem {
        WordsProblem::Count { words } => PassphraseProblem::Count {
            words: count(words),
            expected: count(words::WORDS),
        },
        WordsProblem::Unknown { position } => PassphraseProblem::Unknown {
            position: count(position),
        },
        WordsProblem::TooLong => PassphraseProblem::TooLong,
    }
}

fn passphrase_problem_text(problem: PassphraseProblem) -> String {
    match problem {
        PassphraseProblem::Count { words, expected } => {
            format!("a passphrase is {expected} words, and {words} were typed")
        }
        PassphraseProblem::Unknown { position } => {
            format!("word {position} is not one the app uses")
        }
        PassphraseProblem::TooLong => "that is longer than any passphrase".to_owned(),
    }
}

fn ledger(operation: &'static str) -> impl FnOnce(DeviceError) -> ShareError {
    move |error| ShareError::Ledger {
        operation: operation.to_owned(),
        reason: error.to_string(),
    }
}

fn failed(operation: &str, error: &impl core::fmt::Display) -> ShareError {
    ShareError::Failed {
        operation: operation.to_owned(),
        reason: error.to_string(),
    }
}

/// Runs `work` on the blocking pool.
async fn off_thread<T, F>(operation: &'static str, work: F) -> Result<T, ShareError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, ShareError> + Send + 'static,
{
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| {
        Err(ShareError::Failed {
            operation: operation.to_owned(),
            reason: "the thread it ran on failed".to_owned(),
        })
    })
}

/// Narrowed to u32 at the boundary, as every count is.
fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Widened to u64 at the boundary, as every size is.
fn wide(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}
