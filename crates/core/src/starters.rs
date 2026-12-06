//! The categories a new ledger starts with, on every device.
//!
//! One list, here, because every app seeds its ledger on first open — Android, the Mac and
//! later the iPhone — and copies of a list drift. When a ledger is shared, the lists meet:
//! each starter has the same id on every device ([`starter_id`]) and, untouched, the same
//! stamp ([`SEEDED_AT`]), so two devices hold one set, not two, and only edits travel.
//!
//! Written for the person the product is built for first — a mobile-money wallet in Accra —
//! so "Airtime & data" and "MoMo & bank fees" are here and a mortgage is not. They are
//! ordinary rows: renamed, deleted or added to like any other. They are not `is_system`,
//! which means "shipped by a rule pack and not deletable"; a pack can claim that later.
//!
//! Flat on purpose. One level of nesting is allowed, but a new ledger with subcategories
//! asks someone to understand a tree before they have recorded a single cedi.

use time::OffsetDateTime;
use time::macros::datetime;

use crate::enums::CategoryKind;
use crate::ids::{CategoryId, derived};

/// One starting category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Starter {
    /// What names it for good. Its id comes from this ([`starter_id`]), so a key is never
    /// changed or reused, even if the category's name is reworded.
    pub key: &'static str,
    /// Money in or money out.
    pub kind: CategoryKind,
    /// What a person sees, until they rename it.
    pub name: &'static str,
}

const fn starter(key: &'static str, kind: CategoryKind, name: &'static str) -> Starter {
    Starter { key, kind, name }
}

/// The starting categories, in the order a person sees them. A new one goes at the end.
pub const CATEGORIES: &[Starter] = &[
    starter("food", CategoryKind::Expense, "Food & groceries"),
    starter("eating-out", CategoryKind::Expense, "Eating out"),
    starter("transport", CategoryKind::Expense, "Transport"),
    starter("airtime", CategoryKind::Expense, "Airtime & data"),
    starter("utilities", CategoryKind::Expense, "Utilities"),
    starter("rent", CategoryKind::Expense, "Rent & housing"),
    starter("health", CategoryKind::Expense, "Health"),
    starter("school-fees", CategoryKind::Expense, "School fees"),
    starter("family", CategoryKind::Expense, "Family & support"),
    starter("giving", CategoryKind::Expense, "Giving"),
    starter("clothing", CategoryKind::Expense, "Clothing"),
    starter("fees", CategoryKind::Expense, "MoMo & bank fees"),
    starter("other-spending", CategoryKind::Expense, "Other spending"),
    starter("salary", CategoryKind::Income, "Salary"),
    starter("business", CategoryKind::Income, "Business"),
    starter(
        "gifts-received",
        CategoryKind::Income,
        "Gifts & support received",
    ),
    starter("refunds", CategoryKind::Income, "Refunds"),
    starter("other-income", CategoryKind::Income, "Other income"),
];

/// When an untouched starter says it was written, on every device: before any edit could
/// be, so a rename or a deletion made anywhere wins over the untouched copy everywhere.
pub const SEEDED_AT: OffsetDateTime = datetime!(2000-01-01 00:00:00 UTC);

/// Separates these ids from other derived ones. Never changed.
const STARTER_TAG: &[u8] = b"moneytrack starter category v1";

/// The id of the starter with `key`, the same on every device.
#[must_use]
pub fn starter_id(key: &str) -> CategoryId {
    CategoryId::from_uuid(derived(STARTER_TAG, &[key.as_bytes()]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_starter_is_named_once() {
        let names: HashSet<&str> = CATEGORIES.iter().map(|starter| starter.name).collect();
        assert_eq!(names.len(), CATEGORIES.len());
        let keys: HashSet<&str> = CATEGORIES.iter().map(|starter| starter.key).collect();
        assert_eq!(keys.len(), CATEGORIES.len());
    }

    #[test]
    fn both_sides_of_the_ledger_have_somewhere_to_go() {
        assert!(
            CATEGORIES
                .iter()
                .any(|starter| starter.kind == CategoryKind::Expense)
        );
        assert!(
            CATEGORIES
                .iter()
                .any(|starter| starter.kind == CategoryKind::Income)
        );
    }

    #[test]
    fn a_starter_is_named_by_its_key_alone() {
        // Pinned: every device and every build must arrive at this. Recomputed by hand as
        // SHA-256 over the tag and the key, cut to a version 8 UUID.
        assert_eq!(
            starter_id("food").to_string(),
            "0ba0b15e-c9fe-8eac-90e6-320a5ddd9cf3"
        );
        assert_eq!(starter_id("food").as_uuid().get_version_num(), 8);
        assert_ne!(starter_id("food"), starter_id("rent"));
        let ids: HashSet<CategoryId> = CATEGORIES
            .iter()
            .map(|starter| starter_id(starter.key))
            .collect();
        assert_eq!(ids.len(), CATEGORIES.len());
    }
}
