//! Claiming a slot: how a device joining a shared ledger picks the one it will write.
//!
//! Drive has no write that fails when the file changed since it was read, so two devices
//! joining at once could both take the first empty slot. The claim guards against that the
//! only way the folder allows: a device reads an empty slot again just before writing, writes
//! an empty log under its own id into it, waits for any other device's write to that slot to
//! land, and reads it back. Only if its own claim is still there does it use the slot;
//! otherwise it tries the next. A slot holding anything this device cannot read — another
//! ledger's, a newer app's, damaged — counts as taken and is never written over.
//!
//! The wait is what makes this safe in the ordinary case. After it, a claim that has stood is
//! not overwritten by a write that started before it, and the read just before writing leaves
//! one request's gap for another device to claim the slot unseen. A device whose app is
//! suspended inside that gap, for longer than the wait, can still write its claim over
//! another's. Nothing is lost for good when it does: the other device finds its slot holding
//! someone else's log at its next sync ([`crate::transport::SyncError::SlotTaken`]), claims
//! again, and sends everything it wrote into the new slot ([`crate::transport::Syncer::move_to`]).
//!
//! The push guards the same line from the other side: [`crate::transport::Syncer`] refuses to
//! write a slot that holds another device's log.

use mt_core::ids::DeviceId;

use crate::log::{DeviceLog, Epoch, LogError};
use crate::seal::{LedgerKey, SealError};
use crate::transport::{MAX_SLOT_BYTES, SlotId, Slots};

/// How long a device waits after writing a claim before reading it back, in seconds. Far
/// longer than the gap between another device reading a slot as empty and writing its own
/// claim, which is one request.
pub const CLAIM_SETTLE_SECONDS: u64 = 5;

/// Why no slot was claimed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClaimError {
    /// Every slot is taken. The person who shared the ledger adds slots, and the other
    /// person picks them.
    #[error("every slot of the shared ledger is taken")]
    Full,
    /// Slots hold logs and not one opens: the ledger key is wrong, or every other device
    /// runs a newer app. Nothing was written.
    #[error("slot {slot} cannot be read, nor can any other written slot: {reason}")]
    Unreadable {
        /// The first slot that would not open.
        slot: SlotId,
        /// Why it would not.
        reason: String,
    },
    /// A slot could not be read.
    #[error("could not read slot {slot}: {reason}")]
    Read {
        /// Which slot.
        slot: SlotId,
        /// What the folder said.
        reason: String,
    },
    /// A claim could not be written.
    #[error("could not write a claim to slot {slot}: {reason}")]
    Write {
        /// Which slot.
        slot: SlotId,
        /// What the folder said.
        reason: String,
    },
    /// The claim could not be started or written out as a log.
    #[error("could not write out a claim: {reason}")]
    Log {
        /// What went wrong.
        reason: LogError,
    },
    /// The claim could not be sealed.
    #[error("could not seal a claim: {reason}")]
    Seal {
        /// What went wrong.
        reason: SealError,
    },
}

/// Claims a slot for `device` among `slots_in_order`, trying them in that order, and returns
/// the one it holds.
///
/// A slot already holding this device's log is its own and is returned as it is, so a device
/// that claimed before and forgot which slot finds it again. `settle` is called after each
/// claim is written and must wait [`CLAIM_SETTLE_SECONDS`]; it is passed in so the waiting
/// stays with the caller's own clock and threads.
///
/// # Errors
/// [`ClaimError::Full`] when no slot can be had; [`ClaimError::Unreadable`] when written
/// slots exist and none opens under `key`; the others when the folder fails or the claim
/// cannot be sealed.
pub fn claim_slot<S: Slots>(
    folder: &S,
    key: &LedgerKey,
    device: DeviceId,
    slots_in_order: &[SlotId],
    mut settle: impl FnMut(),
) -> Result<SlotId, ClaimError> {
    let mut surveyed = Vec::with_capacity(slots_in_order.len());
    for slot in slots_in_order {
        let found = holder(folder, key, slot)?;
        if found == Holder::Device(device) {
            return Ok(slot.clone());
        }
        surveyed.push((slot, found));
    }
    refuse_if_none_open(&surveyed)?;
    for (slot, found) in surveyed {
        // Read again just before writing: a settle has passed since the survey for every
        // slot but the first, and another device may have claimed this one meanwhile.
        if found != Holder::Nobody || holder(folder, key, slot)? != Holder::Nobody {
            continue;
        }
        let sealed = sealed_claim(key, device, slot)?;
        folder
            .write(slot, &sealed)
            .map_err(|error| ClaimError::Write {
                slot: slot.clone(),
                reason: error.to_string(),
            })?;
        settle();
        if holder(folder, key, slot)? == Holder::Device(device) {
            return Ok(slot.clone());
        }
    }
    Err(ClaimError::Full)
}

/// [`ClaimError::Unreadable`] when slots were written and none of them opens: a device
/// with the wrong key would otherwise take an empty slot and write under a key no one
/// else holds, or report a ledger full of slots it simply cannot read.
fn refuse_if_none_open(surveyed: &[(&SlotId, Holder)]) -> Result<(), ClaimError> {
    if surveyed
        .iter()
        .any(|(_, found)| matches!(found, Holder::Device(_)))
    {
        return Ok(());
    }
    match surveyed.iter().find_map(|(slot, found)| match found {
        Holder::Unknown(reason) => Some((*slot, reason)),
        _ => None,
    }) {
        Some((slot, reason)) => Err(ClaimError::Unreadable {
            slot: slot.clone(),
            reason: reason.clone(),
        }),
        None => Ok(()),
    }
}

/// An empty log for `device`, sealed for `slot`.
fn sealed_claim(key: &LedgerKey, device: DeviceId, slot: &SlotId) -> Result<Vec<u8>, ClaimError> {
    let epoch = Epoch::random().map_err(|reason| ClaimError::Log { reason })?;
    let claim = DeviceLog::new(device, epoch)
        .encode()
        .map_err(|reason| ClaimError::Log { reason })?;
    key.seal(slot, &claim)
        .map_err(|reason| ClaimError::Seal { reason })
}

/// Who a slot belongs to, as far as this device can tell.
#[derive(Debug, PartialEq, Eq)]
enum Holder {
    /// Empty: no device has written it.
    Nobody,
    /// The device whose log it holds.
    Device(DeviceId),
    /// Something this device cannot read, so not to be touched, and why.
    Unknown(String),
}

fn holder<S: Slots>(folder: &S, key: &LedgerKey, slot: &SlotId) -> Result<Holder, ClaimError> {
    let read = folder.read(slot).map_err(|error| ClaimError::Read {
        slot: slot.clone(),
        reason: error.to_string(),
    })?;
    let Some(sealed) = read else {
        return Ok(Holder::Nobody);
    };
    if sealed.len() > MAX_SLOT_BYTES {
        return Ok(Holder::Unknown(format!(
            "it holds {} bytes, more than the {MAX_SLOT_BYTES} allowed",
            sealed.len()
        )));
    }
    let bytes = match key.open(slot, &sealed) {
        Ok(bytes) => bytes,
        Err(refused) => return Ok(Holder::Unknown(refused.to_string())),
    };
    Ok(match DeviceLog::decode(&bytes) {
        Ok(log) => Holder::Device(log.device_id()),
        Err(refused) => Holder::Unknown(refused.to_string()),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    use uuid::Uuid;

    use super::*;
    use crate::seal::KEY_LEN;

    #[derive(Default)]
    struct Folder(RefCell<BTreeMap<SlotId, Vec<u8>>>, Cell<bool>, Cell<bool>);

    impl Folder {
        fn failing_reads(self) -> Self {
            self.1.set(true);
            self
        }

        fn failing_writes(self) -> Self {
            self.2.set(true);
            self
        }
    }

    impl Slots for Folder {
        type Error = String;

        fn read(&self, slot: &SlotId) -> Result<Option<Vec<u8>>, String> {
            if self.1.get() {
                return Err("offline".to_owned());
            }
            Ok(self.0.borrow().get(slot).cloned())
        }

        fn write(&self, slot: &SlotId, bytes: &[u8]) -> Result<(), String> {
            if self.2.get() {
                return Err("quota exceeded".to_owned());
            }
            self.0.borrow_mut().insert(slot.clone(), bytes.to_vec());
            Ok(())
        }
    }

    const PHONE: DeviceId = DeviceId::from_uuid(Uuid::from_u128(1));
    const MAC: DeviceId = DeviceId::from_uuid(Uuid::from_u128(2));
    const TABLET: DeviceId = DeviceId::from_uuid(Uuid::from_u128(4));

    /// `device`'s empty log, sealed for `slot` under `key`.
    fn claim_by(key: &LedgerKey, device: DeviceId, slot: &str) -> Vec<u8> {
        let log = DeviceLog::new(device, Epoch::random().unwrap());
        key.seal(&SlotId::new(slot), &log.encode().unwrap())
            .unwrap()
    }

    fn key() -> LedgerKey {
        LedgerKey::from_bytes(&[3; KEY_LEN]).unwrap()
    }

    fn slots() -> Vec<SlotId> {
        ["a", "b", "c"].into_iter().map(SlotId::new).collect()
    }

    fn holder_of(folder: &Folder, slot: &str) -> Holder {
        holder(folder, &key(), &SlotId::new(slot)).unwrap()
    }

    fn claim(folder: &Folder, device: DeviceId) -> Result<SlotId, ClaimError> {
        claim_slot(folder, &key(), device, &slots(), || {})
    }

    #[test]
    fn the_first_empty_slot_is_claimed_and_held_after_the_wait() {
        let folder = Folder::default();
        let mut waits = 0;

        let claimed = claim_slot(&folder, &key(), PHONE, &slots(), || waits += 1).unwrap();

        assert_eq!(claimed, SlotId::new("a"));
        assert_eq!(waits, 1);
        assert_eq!(holder_of(&folder, "a"), Holder::Device(PHONE));
        assert_eq!(holder_of(&folder, "b"), Holder::Nobody);
    }

    #[test]
    fn devices_joining_one_after_another_take_slots_in_turn() {
        let folder = Folder::default();
        assert_eq!(claim(&folder, PHONE).unwrap(), SlotId::new("a"));
        assert_eq!(claim(&folder, MAC).unwrap(), SlotId::new("b"));
    }

    #[test]
    fn a_device_that_claimed_before_finds_its_slot_again_without_writing() {
        let folder = Folder::default();
        claim(&folder, MAC).unwrap();
        claim(&folder, PHONE).unwrap();
        let before = folder.0.borrow().clone();
        let mut waits = 0;

        let again = claim_slot(&folder, &key(), PHONE, &slots(), || waits += 1).unwrap();

        assert_eq!(again, SlotId::new("b"));
        assert_eq!(waits, 0);
        assert_eq!(*folder.0.borrow(), before);
    }

    #[test]
    fn a_claim_overwritten_while_it_settles_moves_on_to_the_next_slot() {
        let folder = Folder::default();
        let mut first_wait = true;

        // While the phone waits on slot a, the Mac's claim lands on it.
        let claimed = claim_slot(&folder, &key(), PHONE, &slots(), || {
            if std::mem::take(&mut first_wait) {
                folder
                    .write(&SlotId::new("a"), &claim_by(&key(), MAC, "a"))
                    .unwrap();
            }
        })
        .unwrap();

        assert_eq!(claimed, SlotId::new("b"));
        assert_eq!(holder_of(&folder, "a"), Holder::Device(MAC));
        assert_eq!(holder_of(&folder, "b"), Holder::Device(PHONE));
    }

    #[test]
    fn a_slot_this_device_cannot_read_is_never_written_over() {
        let folder = Folder::default();
        folder.write(&SlotId::new("a"), b"damaged").unwrap();
        let foreign = claim_by(&LedgerKey::generate().unwrap(), MAC, "b");
        folder.write(&SlotId::new("b"), &foreign).unwrap();
        folder
            .write(&SlotId::new("c"), &claim_by(&key(), TABLET, "c"))
            .unwrap();
        let four: Vec<SlotId> = ["a", "b", "c", "d"].into_iter().map(SlotId::new).collect();

        let claimed = claim_slot(&folder, &key(), PHONE, &four, || {}).unwrap();

        assert_eq!(claimed, SlotId::new("d"));
        assert_eq!(folder.0.borrow()[&SlotId::new("a")], b"damaged");
        assert_eq!(folder.0.borrow()[&SlotId::new("b")], foreign);
    }

    #[test]
    fn written_slots_none_of_which_open_mean_the_wrong_key_not_a_free_slot() {
        let folder = Folder::default();
        let stranger = LedgerKey::generate().unwrap();
        folder
            .write(&SlotId::new("a"), &claim_by(&stranger, MAC, "a"))
            .unwrap();
        let before = folder.0.borrow().clone();

        let refused = claim(&folder, PHONE).unwrap_err();

        assert!(
            matches!(&refused, ClaimError::Unreadable { slot, reason }
                if *slot == SlotId::new("a") && reason.contains("does not open")),
            "{refused:?}"
        );
        assert_eq!(*folder.0.borrow(), before);
    }

    #[test]
    fn a_slot_claimed_by_another_while_this_device_waited_is_read_again_and_left() {
        let folder = Folder::default();
        let mut first_wait = true;

        // While the phone waits on slot a, the Mac takes a and the tablet takes b, both of
        // which the phone had surveyed as empty.
        let claimed = claim_slot(&folder, &key(), PHONE, &slots(), || {
            if std::mem::take(&mut first_wait) {
                folder
                    .write(&SlotId::new("a"), &claim_by(&key(), MAC, "a"))
                    .unwrap();
                folder
                    .write(&SlotId::new("b"), &claim_by(&key(), TABLET, "b"))
                    .unwrap();
            }
        })
        .unwrap();

        assert_eq!(claimed, SlotId::new("c"));
        assert_eq!(holder_of(&folder, "b"), Holder::Device(TABLET));
    }

    #[test]
    fn a_folder_that_cannot_be_read_or_written_is_reported_with_its_slot() {
        let unreadable = Folder::default().failing_reads();
        assert_eq!(
            claim(&unreadable, PHONE),
            Err(ClaimError::Read {
                slot: SlotId::new("a"),
                reason: "offline".to_owned()
            })
        );

        let unwritable = Folder::default().failing_writes();
        assert_eq!(
            claim(&unwritable, PHONE),
            Err(ClaimError::Write {
                slot: SlotId::new("a"),
                reason: "quota exceeded".to_owned()
            })
        );
    }

    #[test]
    fn a_slot_too_large_to_read_counts_as_taken() {
        let folder = Folder::default();
        folder
            .write(&SlotId::new("a"), &vec![0; MAX_SLOT_BYTES + 1])
            .unwrap();
        folder
            .write(&SlotId::new("b"), &claim_by(&key(), MAC, "b"))
            .unwrap();

        assert_eq!(claim(&folder, PHONE).unwrap(), SlotId::new("c"));
        assert!(
            matches!(holder_of(&folder, "a"), Holder::Unknown(reason) if reason.contains("bytes"))
        );
    }

    #[test]
    fn a_full_folder_says_so() {
        let folder = Folder::default();
        for device in 10..13 {
            claim(&folder, DeviceId::from_uuid(Uuid::from_u128(device))).unwrap();
        }
        assert_eq!(claim(&folder, PHONE), Err(ClaimError::Full));
        assert_eq!(
            claim_slot(&folder, &key(), PHONE, &[], || {}),
            Err(ClaimError::Full)
        );
    }
}
