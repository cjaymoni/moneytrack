//! Typed row identifiers.
//!
//! Most ids are UUIDv7: time-ordered, so index locality stays good as rows are appended,
//! and generated on whichever device created the row, so two offline devices can insert
//! without coordinating. Rows every device makes the same way — a series' planned rows, the
//! starting categories — get a [`derived`] id instead, so each device makes the same row,
//! not one of its own. Each table gets its own type so an `AccountId` cannot be passed
//! where a `CategoryId` is wanted.

use core::fmt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// The writer a row names when no device wrote it: a row every device makes the same way,
/// until someone edits it. Paired with an early stamp, so any edit is later.
pub const NO_DEVICE: DeviceId = DeviceId::from_uuid(Uuid::nil());

/// An id every device arrives at from the same parts, without talking.
///
/// A version 8 UUID from SHA-256 over `tag` and then each part. The tag keeps one kind of
/// derived id from colliding with another made from the same bytes, and is never changed: a
/// new scheme gets a new tag, since a changed one would rename every row made under it. Not
/// a secret and not a check on anything.
#[must_use]
pub fn derived(tag: &[u8], parts: &[&[u8]]) -> Uuid {
    let mut hasher = Sha256::new().chain_update(tag);
    for part in parts {
        hasher.update(part);
    }
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    for (byte, hashed) in bytes.iter_mut().zip(digest.iter()) {
        *byte = *hashed;
    }
    Uuid::new_v8(bytes)
}

macro_rules! typed_id {
    ($($name:ident, $doc:literal;)*) => {
        $(
            #[doc = $doc]
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
            #[serde(transparent)]
            pub struct $name(Uuid);

            impl $name {
                /// Wraps an existing UUID.
                #[must_use]
                pub const fn from_uuid(id: Uuid) -> Self { Self(id) }

                /// The underlying UUID.
                #[must_use]
                pub const fn as_uuid(&self) -> &Uuid { &self.0 }

                /// Parses the canonical hyphenated form.
                ///
                /// # Errors
                /// [`uuid::Error`] if the text is not a UUID.
                pub fn parse(text: &str) -> Result<Self, uuid::Error> {
                    Uuid::parse_str(text).map(Self)
                }
            }

            impl fmt::Display for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    fmt::Display::fmt(&self.0, f)
                }
            }

            impl From<Uuid> for $name {
                fn from(id: Uuid) -> Self { Self(id) }
            }
        )*
    };
}

typed_id! {
    UserId, "A person's account on the retired server. Unused since `docs/decisions/0004-no-server.md`, and kept until a separate change removes it; the device schema holds exactly one person's data and has no such column.";
    DeviceId, "One installation. Carried on every synced row as the last writer.";
    AccountId, "A cash, mobile-money, bank or card account.";
    TxId, "A transaction row.";
    TransferId, "Pairs the two transaction rows that make up a transfer.";
    CategoryId, "A spending or income category.";
    CategoryRuleId, "A stored pattern that assigns a category.";
    RecurringId, "A recurring template.";
    BudgetId, "A cap on one category in one currency.";
    InboxItemId, "A parsed-but-unconfirmed candidate awaiting review.";
    AttachmentId, "A receipt image or imported file.";
    RulePackId, "A versioned pack of SMS patterns and default categories.";
}
