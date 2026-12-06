//! Holds the SQL schema and the Rust types together.
//!
//! The spellings in the `db/sqlite/` revisions are the same strings `mt-core` reads and
//! writes. Nothing in the compiler connects the two, so this test does: add a variant or a
//! currency on one side only and it fails here rather than on someone's phone or Mac.
//!
//! There was a Postgres schema beside it until the server was retired; see
//! `docs/decisions/0004-no-server.md`.

// Restated although the workspace already forbids it: an integration test is its own crate
// root, and a test is exactly where someone reaches for a shortcut.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::panic)]

use mt_core::enums::{
    AccountKind, BudgetPeriod, CategoryKind, Direction, InboxSource, InboxStatus, MatchedField,
    RecurrenceFreq, RuleOrigin, TxSource, TxStatus,
};
use mt_core::money::Currency;

/// Every device revision, in order: what a fully migrated database holds.
const SQLITE: &str = concat!(
    include_str!("../../../db/sqlite/0001_init.sql"),
    "\n",
    include_str!("../../../db/sqlite/0002_import.sql"),
    "\n",
    include_str!("../../../db/sqlite/0003_shared_ids.sql"),
    "\n",
    include_str!("../../../db/sqlite/0004_counts.sql"),
);

/// The schemas under test, named for the assertion messages. One now; kept as a list so the
/// assertions read the same if a second store is ever added.
const SCHEMAS: &[(&str, &str)] = &[("sqlite", SQLITE)];

/// The tables that carry the change-tracking columns. Nothing reads them while there is no
/// sync, but they are kept so a later sync between a person's own devices — through a file
/// they hold, not a server — has them to work from.
const TRACKED_TABLES: &[&str] = &[
    "accounts",
    "categories",
    "recurring",
    "transactions",
    "category_rules",
    "budgets",
    "attachments",
];

/// The SQL with `--` comments removed, so prose about `DOUBLE PRECISION` is not mistaken
/// for a column declared as one.
fn without_comments(schema: &str) -> String {
    schema
        .lines()
        .map(|line| line.split("--").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The SQL as one line with runs of whitespace collapsed.
///
/// Lets the constraint assertions below survive a `CHECK` being wrapped across two lines,
/// which is formatting, not meaning.
fn flattened(schema: &str) -> String {
    without_comments(schema)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The `IN (...)` list a `CHECK` constraint would have to carry for this set of values.
fn in_list(values: &[&str]) -> String {
    let quoted: Vec<String> = values.iter().map(|v| format!("'{v}'")).collect();
    format!("IN ({})", quoted.join(", "))
}

/// The column names declared by one `CREATE TABLE`, in order.
///
/// Deliberately simple: a column line is indented exactly four spaces and starts with an
/// identifier that is not a table-constraint keyword. The schema file is written that
/// way, and keeping the parser dumb keeps it from quietly matching the wrong thing.
fn columns_of(schema: &str, table: &str) -> Vec<String> {
    const CONSTRAINT_KEYWORDS: &[&str] = &[
        "CONSTRAINT",
        "PRIMARY",
        "FOREIGN",
        "UNIQUE",
        "CHECK",
        "EXCLUDE",
    ];

    let schema = without_comments(schema);
    let header = format!("CREATE TABLE {table} (");
    let start = schema
        .find(&header)
        .unwrap_or_else(|| panic!("no `{table}` table in this schema"))
        + header.len();
    let body = schema.get(start..).unwrap_or_default();
    let end = body
        .find("\n)")
        .unwrap_or_else(|| panic!("`{table}` has no closing paren on its own line"));
    let body = body.get(..end).unwrap_or_default();

    body.lines()
        .filter(|line| line.starts_with("    ") && !line.starts_with("     "))
        .filter_map(|line| line.split_whitespace().next())
        // Skips the tail of a multi-line table constraint, whose closing paren also sits at
        // four spaces.
        .filter(|token| {
            token.starts_with(|c: char| c.is_ascii_alphabetic())
                && token.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
        .filter(|token| !CONSTRAINT_KEYWORDS.contains(&token.to_uppercase().as_str()))
        .map(str::to_owned)
        .collect()
}

macro_rules! assert_check_constraints_cover {
    ($schemas:expr; $($ty:ty),* $(,)?) => {
        $(
            {
                let spellings: Vec<&str> = <$ty>::ALL.iter().map(|v| v.as_str()).collect();
                let expected = in_list(&spellings);
                for (name, schema) in $schemas {
                    assert!(
                        flattened(schema).contains(&expected),
                        "the {name} schema has no CHECK constraint matching {} — expected to \
                         find `{expected}`. Widen the constraint, or fix the variant order.",
                        stringify!($ty)
                    );
                }
            }
        )*
    };
}

#[test]
fn the_schema_constrains_every_enum_column_to_the_variants_the_core_knows() {
    assert_check_constraints_cover!(
        SCHEMAS;
        AccountKind,
        Direction,
        TxStatus,
        TxSource,
        CategoryKind,
        MatchedField,
        BudgetPeriod,
        RecurrenceFreq,
        RuleOrigin,
    );
}

#[test]
fn the_schema_constrains_the_inbox_enums() {
    assert_check_constraints_cover!(SCHEMAS; InboxSource, InboxStatus);
}

#[test]
fn the_schema_accepts_exactly_the_currencies_the_registry_knows() {
    // A code the store accepts but `Currency::parse` does not produces a row mt-core
    // cannot deserialize — and since an unknown code is a hard error, one such row poisons
    // the whole report or restore it arrives in.
    let codes: Vec<&str> = Currency::ALL.iter().map(Currency::code).collect();
    let expected = in_list(&codes);
    for (name, schema) in SCHEMAS {
        assert!(
            flattened(schema).contains(&expected),
            "the {name} schema does not constrain currency to the registry in money.rs — \
             expected to find `{expected}`"
        );
    }
}

#[test]
fn the_schema_cannot_hold_a_floating_point_number() {
    // Money is integer minor units everywhere. A REAL column is how a rounding error gets
    // into a ledger, so the type must not appear at all — not in an amount, not in a rate.
    for (name, schema) in SCHEMAS {
        let schema = without_comments(schema);
        for forbidden in [
            " REAL",
            " FLOAT",
            " DOUBLE PRECISION",
            " NUMERIC",
            " DECIMAL",
            " MONEY",
        ] {
            assert!(
                !schema.to_uppercase().contains(forbidden),
                "the {name} schema uses `{}`; money is integer minor units",
                forbidden.trim()
            );
        }
    }
}

#[test]
fn the_schema_does_not_store_a_balance() {
    // Balances are derived by the walk in mt-core. A stored balance is a second source of
    // truth that drifts, and then needs a repair job, which is the prior art's mistake.
    for (name, schema) in SCHEMAS {
        let lowered = without_comments(schema).to_lowercase();
        for line in lowered.lines() {
            let line = line.trim();
            assert!(
                !line.contains("balance_minor")
                    || line.contains("opening_balance_minor")
                    || line.contains("reported_balance_minor"),
                "the {name} schema looks like it stores a running balance: {line}"
            );
        }
    }
}

#[test]
fn the_schema_has_nowhere_to_put_a_raw_message_or_line() {
    // On-device parsing with no retention is a Play policy requirement for the SMS-based
    // money management exception, and the cheapest way to keep it true is to have no column
    // the text would fit in. The inbox keeps what a statement parser produced and not what
    // it read, for the same reason.
    for (name, schema) in SCHEMAS {
        let lowered = without_comments(schema).to_lowercase();
        for forbidden in [
            "raw_body",
            "message_body",
            "sms_body",
            "raw_message",
            "raw_line",
            "line_text",
        ] {
            assert!(
                !lowered.contains(forbidden),
                "the {name} schema has a `{forbidden}` column; raw source text is never stored"
            );
        }
    }
}

#[test]
fn every_tracked_table_can_say_what_changed_locally() {
    // A later sync would read `WHERE dirty = 1`. It could not read `updated_at > last_sync`,
    // because updated_at on a row from another device is that device's clock.
    for table in TRACKED_TABLES {
        let columns = columns_of(SQLITE, table);
        for required in ["dirty", "server_seq"] {
            assert!(
                columns.iter().any(|column| column == required),
                "`{table}` has no `{required}` column, so a sync could not find local \
                 changes without trusting another device's clock"
            );
        }
    }
}
