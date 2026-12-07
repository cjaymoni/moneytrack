//! Sealing a log under the ledger key before it leaves the device.
//!
//! A shared ledger's logs sit in a Drive folder, so Google holds them, and so does anyone who
//! is later removed from the folder. Each log is encrypted and authenticated under a key only
//! the ledger's devices hold (`docs/PLAN.md`, "End-to-end encryption"). The slot's name is
//! bound into each sealed log too, so a log copied into another slot does not open there:
//! whoever can write the folder can destroy a log, but cannot pass one device's log off as
//! another's.
//!
//! A sealed slot holds the magic `MTSL`, one format byte, a 24-byte random nonce, and the
//! log encrypted with XChaCha20-Poly1305 (the tag in its last 16 bytes).

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

use crate::transport::SlotId;

/// The ledger key's length in bytes.
pub const KEY_LEN: usize = 32;

/// Marks a slot as a sealed Moneytrack log.
const MAGIC: &[u8; 4] = b"MTSL";

/// The sealing format this build writes and reads.
const SEAL_FORMAT: u8 = 1;

const NONCE_LEN: usize = 24;
const HEADER_LEN: usize = MAGIC.len() + 1 + NONCE_LEN;
const TAG_LEN: usize = 16;

/// Why a log could not be sealed or opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SealError {
    /// A ledger key of the wrong length.
    #[error("a ledger key is {KEY_LEN} bytes, not {len}")]
    KeyLength {
        /// The length given.
        len: usize,
    },
    /// The bytes are not a sealed log at all.
    #[error("the slot does not hold a sealed log")]
    NotSealed,
    /// Sealed in a format this build does not know: a newer app wrote it.
    #[error("the log is sealed in format {format}; this app reads format {SEAL_FORMAT}")]
    UnknownFormat {
        /// The format byte found.
        format: u8,
    },
    /// The log does not open under this key in this slot: sealed under another ledger's key,
    /// altered since it was sealed, or copied in from another slot.
    #[error("the log does not open under this ledger's key in this slot")]
    Forged,
    /// A log too long for the cipher to count, some 256 GiB: never one a device writes.
    #[error("the log is too long to seal")]
    TooLong,
    /// The OS gave no randomness for a key or a nonce.
    #[error("no randomness from the OS: {reason}")]
    Randomness {
        /// What the OS said.
        reason: String,
    },
}

/// The key a shared ledger's logs are sealed under, the same on every device of the ledger.
///
/// Wiped from memory when dropped, cipher state included, and never printed.
pub struct LedgerKey {
    bytes: Zeroizing<[u8; KEY_LEN]>,
    // Built once from the bytes in place, so no copy of the key is left behind; the cipher
    // wipes its own copy when dropped.
    cipher: XChaCha20Poly1305,
}

impl core::fmt::Debug for LedgerKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("LedgerKey(..)")
    }
}

impl LedgerKey {
    /// A new key, for a ledger about to be shared.
    ///
    /// # Errors
    /// [`SealError::Randomness`] if the OS gives no random bytes.
    pub fn generate() -> Result<Self, SealError> {
        let mut bytes = Zeroizing::new([0_u8; KEY_LEN]);
        random(bytes.as_mut_slice())?;
        Self::holding(bytes)
    }

    /// The key carried over from another device.
    ///
    /// # Errors
    /// [`SealError::KeyLength`] unless `bytes` is [`KEY_LEN`] long.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, SealError> {
        let array: [u8; KEY_LEN] = bytes
            .try_into()
            .map_err(|_| SealError::KeyLength { len: bytes.len() })?;
        Self::holding(Zeroizing::new(array))
    }

    fn holding(bytes: Zeroizing<[u8; KEY_LEN]>) -> Result<Self, SealError> {
        let cipher = XChaCha20Poly1305::new_from_slice(bytes.as_slice())
            .map_err(|_| SealError::KeyLength { len: bytes.len() })?;
        Ok(Self { bytes, cipher })
    }

    /// The key's bytes, to carry to another device. Handle with the care the key deserves.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.bytes
    }

    /// Seals `log` for `slot`, under a fresh random nonce.
    ///
    /// # Errors
    /// [`SealError::Randomness`] if the OS gives no nonce.
    pub fn seal(&self, slot: &SlotId, log: &[u8]) -> Result<Vec<u8>, SealError> {
        let mut nonce = [0_u8; NONCE_LEN];
        random(&mut nonce)?;
        let header = header(nonce);
        let ciphertext = self
            .cipher
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: log,
                    aad: &associated(&header, slot),
                },
            )
            .map_err(|_| SealError::TooLong)?;
        let mut sealed = Vec::with_capacity(header.len().saturating_add(ciphertext.len()));
        sealed.extend_from_slice(&header);
        sealed.extend_from_slice(&ciphertext);
        Ok(sealed)
    }

    /// Opens what `slot` holds back into the log sealed there.
    ///
    /// # Errors
    /// [`SealError::NotSealed`] for bytes that are not a sealed log,
    /// [`SealError::UnknownFormat`] for a newer sealing format, and [`SealError::Forged`] for a
    /// log that does not open under this key in this slot.
    pub fn open(&self, slot: &SlotId, sealed: &[u8]) -> Result<Vec<u8>, SealError> {
        if sealed.len() < HEADER_LEN.saturating_add(TAG_LEN) {
            return Err(SealError::NotSealed);
        }
        let (header, ciphertext) = sealed.split_at(HEADER_LEN);
        let (magic, rest) = header.split_at(MAGIC.len());
        if magic != MAGIC {
            return Err(SealError::NotSealed);
        }
        let (format, nonce) = rest.split_at(1);
        if format != [SEAL_FORMAT] {
            return Err(SealError::UnknownFormat {
                format: format.first().copied().unwrap_or_default(),
            });
        }
        let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| SealError::NotSealed)?;
        self.cipher
            .decrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: ciphertext,
                    aad: &associated(header, slot),
                },
            )
            .map_err(|_| SealError::Forged)
    }
}

fn header(nonce: [u8; NONCE_LEN]) -> Vec<u8> {
    let mut header = Vec::with_capacity(HEADER_LEN);
    header.extend_from_slice(MAGIC);
    header.push(SEAL_FORMAT);
    header.extend_from_slice(&nonce);
    header
}

/// What the tag covers besides the log: the header, and the slot the log is sealed for.
fn associated(header: &[u8], slot: &SlotId) -> Vec<u8> {
    let mut associated = header.to_vec();
    associated.extend_from_slice(slot.as_str().as_bytes());
    associated
}

fn random(into: &mut [u8]) -> Result<(), SealError> {
    getrandom::fill(into).map_err(|error| SealError::Randomness {
        reason: error.to_string(),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn slot(name: &str) -> SlotId {
        SlotId::new(name)
    }

    #[test]
    fn a_sealed_log_opens_under_the_same_key_in_the_same_slot() {
        let key = LedgerKey::generate().unwrap();
        let log = "{\"format\":1} · ₵ 12.50".as_bytes();

        let sealed = key.seal(&slot("a"), log).unwrap();

        assert_eq!(key.open(&slot("a"), &sealed).unwrap(), log);
        assert_eq!(&sealed[..4], b"MTSL");
        assert!(!sealed.windows(log.len()).any(|window| window == log));
    }

    #[test]
    fn an_empty_log_round_trips() {
        let key = LedgerKey::generate().unwrap();
        let sealed = key.seal(&slot("a"), b"").unwrap();
        assert_eq!(sealed.len(), HEADER_LEN + TAG_LEN);
        assert_eq!(key.open(&slot("a"), &sealed).unwrap(), b"");
    }

    #[test]
    fn sealing_twice_never_gives_the_same_bytes() {
        let key = LedgerKey::generate().unwrap();
        let first = key.seal(&slot("a"), b"same").unwrap();
        let second = key.seal(&slot("a"), b"same").unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn another_ledgers_key_does_not_open_it() {
        let sealed = LedgerKey::generate()
            .unwrap()
            .seal(&slot("a"), b"log")
            .unwrap();
        let other = LedgerKey::generate().unwrap();
        assert_eq!(other.open(&slot("a"), &sealed), Err(SealError::Forged));
    }

    #[test]
    fn a_log_copied_into_another_slot_does_not_open_there() {
        let key = LedgerKey::generate().unwrap();
        let sealed = key.seal(&slot("phone"), b"log").unwrap();
        assert_eq!(key.open(&slot("mac"), &sealed), Err(SealError::Forged));
    }

    #[test]
    fn any_byte_changed_is_caught() {
        let key = LedgerKey::generate().unwrap();
        let sealed = key.seal(&slot("a"), b"a log of some length").unwrap();
        // Past the magic and format byte, every change must fail to open.
        for at in MAGIC.len() + 1..sealed.len() {
            let mut altered = sealed.clone();
            altered[at] ^= 0x01;
            assert_eq!(
                key.open(&slot("a"), &altered),
                Err(SealError::Forged),
                "byte {at}"
            );
        }
    }

    #[test]
    fn what_is_not_a_sealed_log_says_so() {
        let key = LedgerKey::generate().unwrap();
        assert_eq!(key.open(&slot("a"), b""), Err(SealError::NotSealed));
        assert_eq!(
            key.open(&slot("a"), b"{\"format\":1}"),
            Err(SealError::NotSealed)
        );
        let mut wrong_magic = key.seal(&slot("a"), b"log").unwrap();
        wrong_magic[0] = b'X';
        assert_eq!(
            key.open(&slot("a"), &wrong_magic),
            Err(SealError::NotSealed)
        );
    }

    #[test]
    fn a_newer_sealing_format_is_named() {
        let key = LedgerKey::generate().unwrap();
        let mut newer = key.seal(&slot("a"), b"log").unwrap();
        newer[4] = 2;
        assert_eq!(
            key.open(&slot("a"), &newer),
            Err(SealError::UnknownFormat { format: 2 })
        );
    }

    #[test]
    fn a_key_carried_over_opens_what_the_first_sealed() {
        let key = LedgerKey::generate().unwrap();
        let sealed = key.seal(&slot("a"), b"log").unwrap();
        let carried = LedgerKey::from_bytes(key.as_bytes()).unwrap();
        assert_eq!(carried.open(&slot("a"), &sealed).unwrap(), b"log");
    }

    #[test]
    fn a_key_of_the_wrong_length_is_refused() {
        assert_eq!(
            LedgerKey::from_bytes(&[0; 31]).unwrap_err(),
            SealError::KeyLength { len: 31 }
        );
        assert_eq!(
            LedgerKey::from_bytes(&[]).unwrap_err(),
            SealError::KeyLength { len: 0 }
        );
    }

    #[test]
    fn the_key_is_never_printed() {
        let key = LedgerKey::from_bytes(&[0xAB; KEY_LEN]).unwrap();
        assert_eq!(format!("{key:?}"), "LedgerKey(..)");
    }
}
