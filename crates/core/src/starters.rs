//! The categories a new ledger starts with, on every device and on the server.
//!
//! One list, here, because there are two places that seed a ledger — the server at
//! registration and a phone on first open — and two copies of a list drift. When sync
//! arrives, the server's copy and the phone's will meet; they had better already agree.
//!
//! Written for the person the product is built for first — a mobile-money wallet in Accra —
//! so "Airtime & data" and "MoMo & bank fees" are here and a mortgage is not. They are
//! ordinary rows: renamed, deleted or added to like any other. They are not `is_system`,
//! which means "shipped by a rule pack and not deletable"; a pack can claim that later.
//!
//! Flat on purpose. One level of nesting is allowed, but a new ledger with subcategories
//! asks someone to understand a tree before they have recorded a single cedi.

use crate::enums::CategoryKind;

/// The starting categories, in the order a person sees them.
pub const CATEGORIES: &[(CategoryKind, &str)] = &[
    (CategoryKind::Expense, "Food & groceries"),
    (CategoryKind::Expense, "Eating out"),
    (CategoryKind::Expense, "Transport"),
    (CategoryKind::Expense, "Airtime & data"),
    (CategoryKind::Expense, "Utilities"),
    (CategoryKind::Expense, "Rent & housing"),
    (CategoryKind::Expense, "Health"),
    (CategoryKind::Expense, "School fees"),
    (CategoryKind::Expense, "Family & support"),
    (CategoryKind::Expense, "Giving"),
    (CategoryKind::Expense, "Clothing"),
    (CategoryKind::Expense, "MoMo & bank fees"),
    (CategoryKind::Expense, "Other spending"),
    (CategoryKind::Income, "Salary"),
    (CategoryKind::Income, "Business"),
    (CategoryKind::Income, "Gifts & support received"),
    (CategoryKind::Income, "Refunds"),
    (CategoryKind::Income, "Other income"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_starter_is_named_once() {
        let names: HashSet<&str> = CATEGORIES.iter().map(|(_, name)| *name).collect();
        assert_eq!(names.len(), CATEGORIES.len());
    }

    #[test]
    fn both_sides_of_the_ledger_have_somewhere_to_go() {
        assert!(
            CATEGORIES
                .iter()
                .any(|(kind, _)| *kind == CategoryKind::Expense)
        );
        assert!(
            CATEGORIES
                .iter()
                .any(|(kind, _)| *kind == CategoryKind::Income)
        );
    }
}
