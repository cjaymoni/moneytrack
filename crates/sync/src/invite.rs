//! Carrying a shared ledger to another device: where its slots are, and the key they are
//! sealed under.
//!
//! A device joins a shared ledger by being handed an [`Invitation`] from a device already in
//! it (`docs/PLAN.md`, "End-to-end encryption"). It carries the Drive folder, every slot in
//! it — the joining person picks exactly those files in Google's picker — and the ledger key.
//! It travels one of two ways:
//!
//! - As a code ([`Invitation::to_code`]) shown as a QR code on one device and scanned by the
//!   other. The code holds the key in the clear; it is meant to cross a few centimetres of
//!   air between two screens, never to be saved or sent. The screen showing it must keep it
//!   out of screenshots, screen recordings and the app switcher (`FLAG_SECURE` on Android;
//!   on iOS, hidden when captured or sent to the background), and close it once scanned or
//!   after a short while. A key that leaks cannot be taken back: the only remedy is a new
//!   key and a new folder.
//! - Sealed under a passphrase ([`Invitation::seal`]), for when the two devices are not side
//!   by side. The sealed bytes may sit somewhere anyone could copy them and guess at offline,
//!   so the app makes the passphrase up — six random words, [`crate::words`] — rather than let
//!   the person pick something guessable, and stretches it with Argon2id. The cost of
//!   stretching is written in the file and capped on opening, so a planted file cannot ask a
//!   phone for gigabytes.
//!
//! A sealed invitation holds the magic `MTIV`, one format byte, the Argon2id memory (KiB),
//! passes and lanes as little-endian `u32`s, a 16-byte salt, a 24-byte nonce, and the code
//! encrypted with XChaCha20-Poly1305 under the stretched passphrase, the header bound in.

use std::collections::BTreeSet;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::seal::{KEY_LEN, LedgerKey, SealError};
use crate::transport::SlotId;
use crate::words::{self, Passphrase, WordsProblem};

/// The most slots an invitation names: far more than a household's devices. The code as a
/// whole must also fit [`MAX_CODE_BYTES`], which with Drive's ids allows about forty.
pub const MAX_SLOTS: usize = 64;

/// The longest code, in bytes: well inside what one QR code holds (2,953 bytes at its
/// largest), and the first thing checked on anything offered as a code.
pub const MAX_CODE_BYTES: usize = 2_048;

/// The longest sealed invitation, in bytes: a sealed code and nothing more.
const MAX_SEALED_BYTES: usize = HEADER_LEN + MAX_CODE_BYTES + TAG_LEN;

/// The longest folder or slot id accepted, in bytes. Drive's ids are a few dozen.
pub const MAX_ID_BYTES: usize = 256;

/// The code format this build writes and reads.
const CODE_FORMAT: u32 = 1;

/// Marks bytes as a sealed Moneytrack invitation.
const MAGIC: &[u8; 4] = b"MTIV";

/// The sealing format this build writes and reads.
const SEALED_FORMAT: u8 = 1;

const COST_LEN: usize = 12;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const HEADER_LEN: usize = MAGIC.len() + 1 + COST_LEN + SALT_LEN + NONCE_LEN;

/// How hard a passphrase is stretched, in Argon2id's terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cost {
    /// Memory, in KiB.
    memory_kib: u32,
    /// Passes over that memory.
    passes: u32,
    /// Lanes.
    lanes: u32,
}

/// What this build seals with: 64 MiB, three passes, one lane. Well past the usual floor for
/// a password hash (19 MiB, two passes), and still well under a second on a phone, once,
/// when a device joins.
const WRITTEN_COST: Cost = Cost {
    memory_kib: 64 * 1024,
    passes: 3,
    lanes: 1,
};

/// The most an invitation may ask for and still be opened: room for a later build to double
/// the cost, no room for a planted file to exhaust a phone. Argon2 takes its memory all at
/// once, and an allocation that fails ends the app.
const MOST_COST: Cost = Cost {
    memory_kib: 128 * 1024,
    passes: 6,
    lanes: 4,
};

// What this build writes, it must also open.
const _: () = assert!(
    WRITTEN_COST.memory_kib <= MOST_COST.memory_kib
        && WRITTEN_COST.passes <= MOST_COST.passes
        && WRITTEN_COST.lanes <= MOST_COST.lanes
);

/// Why an invitation could not be made, read, sealed or opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InviteError {
    /// The folder or slots are not ones an invitation can name, or a code is not an
    /// invitation.
    #[error("not a usable invitation: {reason}")]
    Invalid {
        /// What is wrong.
        reason: String,
    },
    /// Made by a newer app, in a format this one does not read.
    #[error("the invitation is in format {format}; this app reads format {CODE_FORMAT}")]
    TooNew {
        /// The format found.
        format: u32,
    },
    /// What was typed is not a passphrase the app made: a word off its list, or not
    /// [`words::WORDS`] words. Told before any stretching, so a typo costs no wait.
    #[error("{}", passphrase_problem(*.0))]
    Passphrase(WordsProblem),
    /// The passphrase does not open it, or it was altered: the two cannot be told apart.
    #[error("the passphrase does not open this invitation, or it was altered")]
    WrongPassphrase,
    /// It asks for more memory or time to open than this app allows.
    #[error("the invitation asks for more work to open than this app allows")]
    TooCostly,
    /// The key it carries is not a ledger key.
    #[error("the invitation's key is not a ledger key: {0}")]
    Key(SealError),
    /// The OS gave no randomness for a salt or a nonce.
    #[error("no randomness from the OS: {reason}")]
    Randomness {
        /// What the OS said.
        reason: String,
    },
}

/// The shared folder a ledger's slots are in, named the way the folder's host names it (a
/// Drive folder id).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FolderId(String);

impl FolderId {
    /// The folder called `name`.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    /// Its name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for FolderId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// An invitation sealed by [`Invitation::seal`], and the passphrase that opens it.
#[derive(Debug)]
pub struct SealedInvitation {
    /// The sealed bytes, safe to send or save.
    pub bytes: Vec<u8>,
    /// The words that open them, to show the person and nowhere else.
    pub passphrase: Passphrase,
}

/// Everything a device needs to join a shared ledger. The key inside is never printed.
#[derive(Debug)]
pub struct Invitation {
    folder: FolderId,
    slots: Vec<SlotId>,
    key: LedgerKey,
}

/// An invitation as text: what a QR code carries, and what a sealed invitation seals.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Code<'a> {
    /// Already checked through [`FormatOnly`]; named so the field is not unknown.
    #[serde(rename = "format")]
    _format: u32,
    folder: FolderId,
    slots: Vec<SlotId>,
    /// The ledger key, as lowercase hex, borrowed from the text so no copy is left behind.
    /// Hex never needs escaping, so a key that does is refused.
    key: &'a str,
}

/// [`Code`] as written, borrowing, so the hex key lives only in one wiped string.
#[derive(Serialize)]
struct CodeOut<'a> {
    format: u32,
    folder: &'a FolderId,
    slots: &'a [SlotId],
    key: &'a str,
}

/// Read first, so a newer format is told apart from a broken one.
#[derive(Deserialize)]
struct FormatOnly {
    format: u32,
}

impl Invitation {
    /// An invitation to the ledger whose slots are `slots` in `folder`, sealed under `key`.
    ///
    /// # Errors
    /// [`InviteError::Invalid`] for no slots, more than [`MAX_SLOTS`], a slot named twice, an
    /// id that is empty, longer than [`MAX_ID_BYTES`], or holds anything but printable ASCII
    /// without spaces, or ids that together make a code longer than [`MAX_CODE_BYTES`].
    pub fn new(folder: FolderId, slots: Vec<SlotId>, key: LedgerKey) -> Result<Self, InviteError> {
        check_id("folder", folder.as_str())?;
        if slots.is_empty() {
            return Err(invalid("it names no slots"));
        }
        if slots.len() > MAX_SLOTS {
            return Err(invalid(format!(
                "it names {} slots, more than the {MAX_SLOTS} allowed",
                slots.len()
            )));
        }
        let mut seen = BTreeSet::new();
        for slot in &slots {
            check_id("slot", slot.as_str())?;
            if !seen.insert(slot) {
                return Err(invalid(format!("it names slot {slot} twice")));
            }
        }
        let length = code_length(&folder, &slots)?;
        if length > MAX_CODE_BYTES {
            return Err(invalid(format!(
                "its code would be {length} bytes, more than the {MAX_CODE_BYTES} a QR code is \
                 given"
            )));
        }
        Ok(Self { folder, slots, key })
    }

    /// The shared folder.
    #[must_use]
    pub const fn folder(&self) -> &FolderId {
        &self.folder
    }

    /// Every slot in the folder, in the order the inviting device listed them.
    #[must_use]
    pub fn slots(&self) -> &[SlotId] {
        &self.slots
    }

    /// The key the slots are sealed under.
    #[must_use]
    pub const fn key(&self) -> &LedgerKey {
        &self.key
    }

    /// The invitation as text for a QR code. It holds the key in the clear: show it, never
    /// save or send it. Wiped from memory when dropped.
    ///
    /// # Errors
    /// [`InviteError::Invalid`] only if it cannot be written as JSON, which an invitation
    /// made by [`Invitation::new`] always can.
    pub fn to_code(&self) -> Result<Zeroizing<String>, InviteError> {
        let key = Zeroizing::new(to_hex(self.key.as_bytes()));
        let code = CodeOut {
            format: CODE_FORMAT,
            folder: &self.folder,
            slots: &self.slots,
            key: &key,
        };
        // Sized for the longest code, which `new` guarantees, so writing never moves the
        // bytes and leaves a copy of the key behind unwiped.
        let mut buffer = Zeroizing::new(Vec::with_capacity(MAX_CODE_BYTES));
        serde_json::to_writer(&mut *buffer, &code).map_err(|error| invalid(error.to_string()))?;
        let text = String::from_utf8(core::mem::take(&mut *buffer))
            .map_err(|_| invalid("its code is not text"))?;
        Ok(Zeroizing::new(text))
    }

    /// Reads an invitation from the text of its code.
    ///
    /// # Errors
    /// [`InviteError::TooNew`] for a code from a newer app, [`InviteError::Key`] for a key of
    /// the wrong length, and [`InviteError::Invalid`] for anything that is not an invitation
    /// or names its folder and slots as [`Invitation::new`] refuses.
    pub fn from_code(text: &str) -> Result<Self, InviteError> {
        if text.len() > MAX_CODE_BYTES {
            return Err(invalid("it is longer than any invitation"));
        }
        let FormatOnly { format } = serde_json::from_str(text)
            .map_err(|_| invalid("it is not the text of an invitation"))?;
        check_format(format, CODE_FORMAT)?;
        let code: Code<'_> = serde_json::from_str(text)
            .map_err(|_| invalid("it is not the text of an invitation"))?;
        let bytes = from_hex(code.key).ok_or_else(|| invalid("its key is not hex"))?;
        let key = LedgerKey::from_bytes(&bytes).map_err(InviteError::Key)?;
        Self::new(code.folder, code.slots, key)
    }

    /// The invitation sealed under a passphrase made up for it, to travel where others could
    /// copy it. Show the person the passphrase, to type on the other device; it is not kept
    /// anywhere, so a lost one means sealing the invitation again. Stretching it takes most
    /// of a second on a phone: call this off the main thread, as [`Invitation::open`] too.
    ///
    /// # Errors
    /// [`InviteError::Randomness`] if the OS gives no randomness for the words, the salt or
    /// the nonce.
    pub fn seal(&self) -> Result<SealedInvitation, InviteError> {
        let passphrase = words::generate().map_err(|error| InviteError::Randomness {
            reason: error.to_string(),
        })?;
        let bytes = self.seal_at(passphrase.as_str(), WRITTEN_COST)?;
        Ok(SealedInvitation { bytes, passphrase })
    }

    /// Seals under `passphrase`, which is in the form [`words::canonical`] gives.
    fn seal_at(&self, passphrase: &str, cost: Cost) -> Result<Vec<u8>, InviteError> {
        let mut salt = [0_u8; SALT_LEN];
        random(&mut salt)?;
        let mut nonce = [0_u8; NONCE_LEN];
        random(&mut nonce)?;
        let header = header(cost, &salt, &nonce);
        let cipher = stretched(passphrase, &salt, cost)
            .ok_or_else(|| invalid("the passphrase could not be stretched"))?;
        let code = self.to_code()?;
        let ciphertext = cipher
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: code.as_bytes(),
                    aad: &header,
                },
            )
            .map_err(|_| invalid("it is too long to seal"))?;
        let mut sealed = header;
        sealed.extend_from_slice(&ciphertext);
        Ok(sealed)
    }

    /// Opens an invitation sealed by [`Invitation::seal`].
    ///
    /// `typed` is the passphrase as the person typed it: capitals and the spaces between the
    /// words do not matter. Stretching it takes up to 128 MiB and most of a second on a
    /// phone: call this off the main thread, as [`Invitation::seal`] too.
    ///
    /// # Errors
    /// [`InviteError::Invalid`] for bytes that are not a sealed invitation,
    /// [`InviteError::TooNew`] for a newer format, [`InviteError::TooCostly`] for one asking
    /// more work than this app allows, [`InviteError::Passphrase`] for typed words that are
    /// not a passphrase the app made, [`InviteError::WrongPassphrase`] when it does not open,
    /// and as [`Invitation::from_code`] for what is inside.
    pub fn open(sealed: &[u8], typed: &str) -> Result<Self, InviteError> {
        if sealed.len() < HEADER_LEN.saturating_add(TAG_LEN) || sealed.len() > MAX_SEALED_BYTES {
            return Err(invalid("it is not a sealed invitation"));
        }
        let (header, ciphertext) = sealed.split_at(HEADER_LEN);
        let (magic, rest) = header.split_at(MAGIC.len());
        if magic != MAGIC {
            return Err(invalid("it is not a sealed invitation"));
        }
        let (format, rest) = rest.split_at(1);
        let format = format.first().copied().unwrap_or_default();
        check_format(u32::from(format), u32::from(SEALED_FORMAT))?;
        let (cost, rest) = rest.split_at(COST_LEN);
        let (salt, nonce) = rest.split_at(SALT_LEN);
        let cost = read_cost(cost).ok_or_else(|| invalid("its header is damaged"))?;
        if cost.memory_kib > MOST_COST.memory_kib
            || cost.passes > MOST_COST.passes
            || cost.lanes > MOST_COST.lanes
        {
            return Err(InviteError::TooCostly);
        }
        let nonce: [u8; NONCE_LEN] = nonce
            .try_into()
            .map_err(|_| invalid("its header is damaged"))?;
        let passphrase = words::canonical(typed).map_err(InviteError::Passphrase)?;
        let cipher = stretched(&passphrase, salt, cost)
            .ok_or_else(|| invalid("its header asks for a cost Argon2 refuses"))?;
        let code = Zeroizing::new(
            cipher
                .decrypt(
                    &XNonce::from(nonce),
                    Payload {
                        msg: ciphertext,
                        aad: header,
                    },
                )
                .map_err(|_| InviteError::WrongPassphrase)?,
        );
        let text = core::str::from_utf8(&code).map_err(|_| invalid("what it holds is not text"))?;
        Self::from_code(text)
    }
}

/// Refuses an id an invitation cannot carry: one a QR code, a file name or a log line could
/// mangle or be misled by.
fn check_id(what: &str, id: &str) -> Result<(), InviteError> {
    if id.is_empty() {
        return Err(invalid(format!("a {what} id is empty")));
    }
    if id.len() > MAX_ID_BYTES {
        return Err(invalid(format!(
            "a {what} id is {} bytes, more than the {MAX_ID_BYTES} allowed",
            id.len()
        )));
    }
    if !id.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(invalid(format!(
            "a {what} id holds something other than printable ASCII"
        )));
    }
    Ok(())
}

fn passphrase_problem(problem: WordsProblem) -> String {
    match problem {
        WordsProblem::Count { words } => {
            format!("the passphrase is {} words, not {words}", words::WORDS)
        }
        WordsProblem::Unknown { position } => {
            format!("word {position} of the passphrase is not one the app uses")
        }
        WordsProblem::TooLong => "the passphrase is far longer than any the app makes".to_owned(),
    }
}

/// A format this build reads, one from a newer app, or neither.
fn check_format(found: u32, current: u32) -> Result<(), InviteError> {
    match found.cmp(&current) {
        core::cmp::Ordering::Equal => Ok(()),
        core::cmp::Ordering::Greater => Err(InviteError::TooNew { format: found }),
        core::cmp::Ordering::Less => {
            Err(invalid(format!("format {found} is not one any app wrote")))
        }
    }
}

/// How long the code for `folder` and `slots` is, in bytes.
fn code_length(folder: &FolderId, slots: &[SlotId]) -> Result<usize, InviteError> {
    let stand_in = "0".repeat(KEY_LEN * 2);
    let code = CodeOut {
        format: CODE_FORMAT,
        folder,
        slots,
        key: &stand_in,
    };
    serde_json::to_vec(&code)
        .map(|bytes| bytes.len())
        .map_err(|error| invalid(error.to_string()))
}

/// The cipher for `passphrase`, stretched with Argon2id over `salt` at `cost`, or `None` if
/// Argon2 refuses the cost or the salt.
fn stretched(passphrase: &str, salt: &[u8], cost: Cost) -> Option<XChaCha20Poly1305> {
    let params = Params::new(cost.memory_kib, cost.passes, cost.lanes, Some(KEY_LEN)).ok()?;
    let mut key = Zeroizing::new([0_u8; KEY_LEN]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), salt, key.as_mut_slice())
        .ok()?;
    XChaCha20Poly1305::new_from_slice(key.as_slice()).ok()
}

fn header(cost: Cost, salt: &[u8; SALT_LEN], nonce: &[u8; NONCE_LEN]) -> Vec<u8> {
    let mut header = Vec::with_capacity(HEADER_LEN);
    header.extend_from_slice(MAGIC);
    header.push(SEALED_FORMAT);
    header.extend_from_slice(&cost.memory_kib.to_le_bytes());
    header.extend_from_slice(&cost.passes.to_le_bytes());
    header.extend_from_slice(&cost.lanes.to_le_bytes());
    header.extend_from_slice(salt);
    header.extend_from_slice(nonce);
    header
}

fn read_cost(bytes: &[u8]) -> Option<Cost> {
    let word = |at: usize| -> Option<u32> {
        let four: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(u32::from_le_bytes(four))
    };
    Some(Cost {
        memory_kib: word(0)?,
        passes: word(4)?,
        lanes: word(8)?,
    })
}

fn to_hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        for nibble in [byte >> 4, byte & 0x0F] {
            // A nibble is below 16, so always a digit.
            text.extend(char::from_digit(u32::from(nibble), 16));
        }
    }
    text
}

fn from_hex(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    if text.len() % 2 != 0 {
        return None;
    }
    let digit = |byte: u8| -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        }
    };
    let mut bytes = Zeroizing::new(Vec::with_capacity(text.len() / 2));
    for pair in text.as_bytes().chunks_exact(2) {
        let [high, low] = pair else { return None };
        bytes.push(digit(*high)? << 4 | digit(*low)?);
    }
    Some(bytes)
}

fn random(into: &mut [u8]) -> Result<(), InviteError> {
    getrandom::fill(into).map_err(|error| InviteError::Randomness {
        reason: error.to_string(),
    })
}

fn invalid(reason: impl Into<String>) -> InviteError {
    InviteError::Invalid {
        reason: reason.into(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    const PASSPHRASE: &str = "abacus abdomen abdominal abide abiding ability";

    /// Six list words, but not the ones it was sealed under.
    const OTHER_WORDS: &str = "abacus abdomen abdominal abide abiding zoom";

    /// Cheap enough that the tests stay fast; the written cost has its own test.
    const TEST_COST: Cost = Cost {
        memory_kib: 64,
        passes: 1,
        lanes: 1,
    };

    fn key() -> LedgerKey {
        LedgerKey::from_bytes(&[0x5A; KEY_LEN]).unwrap()
    }

    fn slots(n: usize) -> Vec<SlotId> {
        (1..=n).map(|i| SlotId::new(format!("slot-{i}"))).collect()
    }

    fn invitation() -> Invitation {
        Invitation::new(FolderId::new("folder-1"), slots(8), key()).unwrap()
    }

    fn same(left: &Invitation, right: &Invitation) {
        assert_eq!(left.folder(), right.folder());
        assert_eq!(left.slots(), right.slots());
        assert_eq!(left.key().as_bytes(), right.key().as_bytes());
    }

    #[test]
    fn a_code_reads_back_as_the_same_invitation() {
        let invitation = invitation();
        let code = invitation.to_code().unwrap();

        same(&Invitation::from_code(&code).unwrap(), &invitation);
    }

    #[test]
    fn a_sealed_invitation_opens_under_its_passphrase() {
        let invitation = invitation();
        let sealed = invitation.seal_at(PASSPHRASE, TEST_COST).unwrap();

        same(&Invitation::open(&sealed, PASSPHRASE).unwrap(), &invitation);
    }

    #[test]
    fn an_invitation_sealed_at_the_written_cost_opens_under_the_words_made_for_it() {
        let invitation = invitation();
        let sealed = invitation.seal().unwrap();

        assert_eq!(
            read_cost(&sealed.bytes[MAGIC.len() + 1..][..COST_LEN]),
            Some(WRITTEN_COST)
        );
        assert_eq!(sealed.passphrase.as_str().split(' ').count(), words::WORDS);
        same(
            &Invitation::open(&sealed.bytes, sealed.passphrase.as_str()).unwrap(),
            &invitation,
        );
        assert!(!format!("{sealed:?}").contains(sealed.passphrase.as_str()));
    }

    #[test]
    fn a_sealed_invitation_holds_no_key_or_id_in_the_clear() {
        let sealed = invitation().seal_at(PASSPHRASE, TEST_COST).unwrap();
        let hex = to_hex(key().as_bytes());

        assert!(!sealed.windows(KEY_LEN).any(|w| w == key().as_bytes()));
        assert!(!sealed.windows(hex.len()).any(|w| w == hex.as_bytes()));
        assert!(!sealed.windows(8).any(|w| w == b"folder-1"));
    }

    #[test]
    fn the_wrong_passphrase_or_an_altered_byte_does_not_open() {
        let sealed = invitation().seal_at(PASSPHRASE, TEST_COST).unwrap();
        assert_eq!(
            Invitation::open(&sealed, OTHER_WORDS).unwrap_err(),
            InviteError::WrongPassphrase
        );
        for at in [HEADER_LEN - 1, HEADER_LEN, sealed.len() - 1] {
            let mut altered = sealed.clone();
            altered[at] ^= 1;
            assert_eq!(
                Invitation::open(&altered, PASSPHRASE).unwrap_err(),
                InviteError::WrongPassphrase,
                "byte {at}"
            );
        }
    }

    #[test]
    fn the_words_typed_with_capitals_and_odd_spacing_open_it() {
        let sealed = invitation().seal_at(PASSPHRASE, TEST_COST).unwrap();

        assert!(
            Invitation::open(
                &sealed,
                " Abacus  ABDOMEN abdominal\nabide abiding Ability "
            )
            .is_ok()
        );
    }

    #[test]
    fn words_that_are_not_a_passphrase_the_app_made_are_named() {
        let sealed = invitation().seal_at(PASSPHRASE, TEST_COST).unwrap();

        assert_eq!(
            Invitation::open(&sealed, "correkt horse battery staple").unwrap_err(),
            InviteError::Passphrase(WordsProblem::Unknown { position: 1 })
        );
        assert_eq!(
            Invitation::open(&sealed, "abacus abdomen abdominal").unwrap_err(),
            InviteError::Passphrase(WordsProblem::Count { words: 3 })
        );
        assert_eq!(
            Invitation::open(&sealed, "abacus abdomen abdominl abide abiding ability")
                .unwrap_err()
                .to_string(),
            "word 3 of the passphrase is not one the app uses"
        );
    }

    #[test]
    fn what_is_wrong_with_typed_words_is_said_plainly() {
        let said = |problem| InviteError::Passphrase(problem).to_string();

        assert_eq!(
            said(WordsProblem::Count { words: 4 }),
            "the passphrase is 6 words, not 4"
        );
        assert_eq!(
            said(WordsProblem::Unknown { position: 2 }),
            "word 2 of the passphrase is not one the app uses"
        );
        assert_eq!(
            said(WordsProblem::TooLong),
            "the passphrase is far longer than any the app makes"
        );
    }

    #[test]
    fn each_seal_makes_up_new_words() {
        let invitation = invitation();
        let first = invitation.seal().unwrap();
        let second = invitation.seal().unwrap();

        assert_ne!(first.passphrase.as_str(), second.passphrase.as_str());
        assert_eq!(
            Invitation::open(&second.bytes, first.passphrase.as_str()).unwrap_err(),
            InviteError::WrongPassphrase
        );
    }

    #[test]
    fn an_invitation_asking_too_much_work_is_refused_before_any() {
        let mut sealed = invitation().seal_at(PASSPHRASE, TEST_COST).unwrap();
        let memory = MAGIC.len() + 1;
        sealed[memory..memory + 4].copy_from_slice(&u32::MAX.to_le_bytes());

        assert_eq!(
            Invitation::open(&sealed, PASSPHRASE).unwrap_err(),
            InviteError::TooCostly
        );
    }

    #[test]
    fn bytes_that_are_not_a_sealed_invitation_are_refused() {
        for bytes in [
            &b""[..],
            b"MTSL and then some bytes",
            &[0_u8; HEADER_LEN + TAG_LEN],
        ] {
            assert!(matches!(
                Invitation::open(bytes, PASSPHRASE).unwrap_err(),
                InviteError::Invalid { .. }
            ));
        }
    }

    #[test]
    fn a_newer_format_is_told_apart_from_a_broken_one() {
        let mut sealed = invitation().seal_at(PASSPHRASE, TEST_COST).unwrap();
        sealed[MAGIC.len()] = 2;
        assert_eq!(
            Invitation::open(&sealed, PASSPHRASE).unwrap_err(),
            InviteError::TooNew { format: 2 }
        );
        assert_eq!(
            Invitation::from_code(r#"{"format":2,"anything":"new"}"#).unwrap_err(),
            InviteError::TooNew { format: 2 }
        );
    }

    #[test]
    fn a_code_that_is_not_an_invitation_is_refused() {
        let hex = to_hex(key().as_bytes());
        let cases = [
            String::new(),
            "not json".to_owned(),
            r#"{"format":1}"#.to_owned(),
            format!(r#"{{"format":1,"folder":"f","slots":["s"],"key":"{hex}","more":1}}"#),
            format!(
                r#"{{"format":1,"folder":"f","slots":["s"],"key":"{}"}}"#,
                "zz".repeat(32)
            ),
            format!(r#"{{"format":1,"folder":"f","slots":[],"key":"{hex}"}}"#),
            format!(r#"{{"format":1,"folder":"","slots":["s"],"key":"{hex}"}}"#),
        ];
        for text in cases {
            assert!(
                matches!(
                    Invitation::from_code(&text).unwrap_err(),
                    InviteError::Invalid { .. }
                ),
                "{text}"
            );
        }
        let short_key = r#"{"format":1,"folder":"f","slots":["s"],"key":"abcd"}"#;
        assert_eq!(
            Invitation::from_code(short_key).unwrap_err(),
            InviteError::Key(SealError::KeyLength { len: 2 })
        );
    }

    #[test]
    fn folders_and_slots_an_invitation_cannot_carry_are_refused() {
        let refused = |folder: &str, slots: Vec<SlotId>| {
            matches!(
                Invitation::new(FolderId::new(folder), slots, key()).unwrap_err(),
                InviteError::Invalid { .. }
            )
        };
        assert!(refused("", slots(1)));
        assert!(refused("a folder", slots(1)));
        assert!(refused("f\u{0}", slots(1)));
        assert!(refused("dossier-\u{e9}", slots(1)));
        assert!(refused(&"f".repeat(MAX_ID_BYTES + 1), slots(1)));
        assert!(refused("f", Vec::new()));
        assert!(refused("f", slots(MAX_SLOTS + 1)));
        assert!(refused("f", vec![SlotId::new("s"), SlotId::new("s")]));
        assert!(refused("f", vec![SlotId::new("")]));
        assert!(Invitation::new(FolderId::new("f"), slots(MAX_SLOTS), key()).is_ok());
    }

    #[test]
    fn the_key_is_never_printed() {
        let printed = format!("{:?}", invitation());

        assert!(!printed.contains(&to_hex(key().as_bytes())), "{printed}");
        assert!(printed.contains("LedgerKey(..)"));
    }

    #[test]
    fn a_household_invitation_with_drive_ids_fits_one_qr_code_comfortably() {
        // Drive's file ids are 33 characters.
        let id = |n: usize| format!("1{n:0>32}");
        let slots: Vec<SlotId> = (0..8).map(|n| SlotId::new(id(n))).collect();
        let invitation = Invitation::new(FolderId::new(id(99)), slots, key()).unwrap();

        let code = invitation.to_code().unwrap();

        assert!(code.len() < 1_000, "{} bytes", code.len());
    }

    #[test]
    fn ids_too_long_together_for_a_qr_code_are_refused() {
        let slots: Vec<SlotId> = (0..MAX_SLOTS)
            .map(|n| SlotId::new(format!("{n:0>40}")))
            .collect();

        let refused = Invitation::new(FolderId::new("f"), slots, key()).unwrap_err();

        assert!(
            matches!(refused, InviteError::Invalid { .. }),
            "{refused:?}"
        );
    }

    #[test]
    fn input_longer_than_any_invitation_is_refused_before_it_is_read() {
        let text = format!(r#"{{"format":1,"pad":"{}"}}"#, "a".repeat(MAX_CODE_BYTES));
        assert!(matches!(
            Invitation::from_code(&text).unwrap_err(),
            InviteError::Invalid { .. }
        ));
        let mut sealed = invitation().seal_at(PASSPHRASE, TEST_COST).unwrap();
        sealed.resize(MAX_SEALED_BYTES + 1, 0);
        assert!(matches!(
            Invitation::open(&sealed, PASSPHRASE).unwrap_err(),
            InviteError::Invalid { .. }
        ));
        let sealed = invitation().seal_at(PASSPHRASE, TEST_COST).unwrap();
        let endless = "a".repeat(1 << 20);
        assert_eq!(
            Invitation::open(&sealed, &endless).unwrap_err(),
            InviteError::Passphrase(WordsProblem::TooLong)
        );
    }

    #[test]
    fn an_older_or_unknown_format_is_broken_not_newer() {
        let mut sealed = invitation().seal_at(PASSPHRASE, TEST_COST).unwrap();
        sealed[MAGIC.len()] = 0;
        assert!(matches!(
            Invitation::open(&sealed, PASSPHRASE).unwrap_err(),
            InviteError::Invalid { .. }
        ));
        assert!(matches!(
            Invitation::from_code(r#"{"format":0}"#).unwrap_err(),
            InviteError::Invalid { .. }
        ));
    }

    #[test]
    fn a_key_written_with_an_escape_is_refused() {
        let hex = to_hex(key().as_bytes());
        let escaped = format!(
            r#"{{"format":1,"folder":"f","slots":["s"],"key":"\u0030{}"}}"#,
            &hex[1..]
        );

        assert!(matches!(
            Invitation::from_code(&escaped).unwrap_err(),
            InviteError::Invalid { .. }
        ));
    }

    #[test]
    fn hex_round_trips_every_byte() {
        let bytes: Vec<u8> = (0..=255).collect();
        assert_eq!(*from_hex(&to_hex(&bytes)).unwrap(), bytes);
        assert!(from_hex("abc").is_none());
        assert!(from_hex("AB").is_none());
    }
}
