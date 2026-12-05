//! A report on a period, and the CSV written from it.

#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::{ACCRA, GHS, USD, account, category, id, minus_ten, sync, transaction, transfer_pair};
use mt_core::breakdown::breakdown;
use mt_core::budget::Period;
use mt_core::enums::{Direction, TxStatus};
use mt_core::ids::AccountId;
use mt_core::ledger::BalanceBasis;
use mt_core::model::{Account, Category, Transaction};
use mt_core::money::{Currency, Money};
use mt_core::report::{CSV_HEADER, Report, UNKNOWN_ACCOUNT, csv, report, text_cell};
use time::OffsetDateTime;
use time::macros::{date, datetime, offset};

const NOVEMBER: Period = Period {
    starts_on: date!(2026 - 11 - 01),
    ends_on: date!(2026 - 11 - 30),
};

fn wallet() -> Account {
    Account {
        name: "Wallet".to_owned(),
        ..account()
    }
}

fn row(
    account: &Account,
    direction: Direction,
    minor: i64,
    at: OffsetDateTime,
    label: &str,
) -> Transaction {
    Transaction {
        account_id: account.id,
        direction,
        amount: Money::new(minor, account.currency),
        booked_at: at,
        label: label.to_owned(),
        ..transaction()
    }
}

// ----------------------------------------------------------------------------- rows ----

#[test]
fn a_period_with_nothing_in_it_has_no_sections() {
    let wallet = wallet();
    let october = row(
        &wallet,
        Direction::Out,
        500,
        datetime!(2026-10-31 12:00 UTC),
        "Kenkey",
    );

    let made = report(&[wallet], &[october], &[], NOVEMBER, ACCRA).unwrap();

    assert_eq!(made.period, NOVEMBER);
    assert!(made.sections.is_empty());
}

#[test]
fn only_rows_that_happened_in_the_period_are_listed_oldest_first() {
    let wallet = wallet();
    let later = row(
        &wallet,
        Direction::Out,
        700,
        datetime!(2026-11-20 08:00 UTC),
        "Fuel",
    );
    let earlier = row(
        &wallet,
        Direction::Out,
        500,
        datetime!(2026-11-02 08:00 UTC),
        "Kenkey",
    );
    let planned = Transaction {
        status: TxStatus::Pending,
        recurring_id: Some(id()),
        ..row(
            &wallet,
            Direction::Out,
            150_000,
            datetime!(2026-11-25 08:00 UTC),
            "Rent",
        )
    };
    let pending = Transaction {
        status: TxStatus::Pending,
        ..row(
            &wallet,
            Direction::Out,
            900,
            datetime!(2026-11-24 08:00 UTC),
            "Card hold",
        )
    };
    let deleted = Transaction {
        sync: mt_core::model::SyncMeta {
            deleted_at: Some(datetime!(2026-11-21 08:00 UTC)),
            ..sync()
        },
        ..row(
            &wallet,
            Direction::Out,
            300,
            datetime!(2026-11-21 08:00 UTC),
            "Mistake",
        )
    };
    let december = row(
        &wallet,
        Direction::Out,
        100,
        datetime!(2026-12-01 00:00 UTC),
        "Next month",
    );

    let made = report(
        &[wallet],
        &[later, planned, pending, deleted, december, earlier],
        &[],
        NOVEMBER,
        ACCRA,
    )
    .unwrap();

    let labels: Vec<&str> = made.sections[0]
        .rows
        .iter()
        .map(|it| it.label.as_str())
        .collect();
    assert_eq!(labels, ["Kenkey", "Fuel"]);
    assert_eq!(
        made.sections[0].breakdown.spending.total,
        Money::new(1200, GHS)
    );
}

#[test]
fn a_row_is_dated_and_counted_by_the_local_date_in_the_zone() {
    let wallet = wallet();
    // 1 December 05:00 UTC is still 30 November ten hours behind.
    let late = row(
        &wallet,
        Direction::Out,
        500,
        datetime!(2026-12-01 05:00 UTC),
        "Late supper",
    );

    let made = report(&[wallet], &[late], &[], NOVEMBER, minus_ten()).unwrap();

    assert_eq!(made.sections[0].rows[0].date, date!(2026 - 11 - 30));
}

#[test]
fn the_first_day_is_read_in_the_zone_too() {
    let wallet = wallet();
    // 1 November 05:00 UTC is 31 October ten hours behind: before the period there.
    let behind = row(
        &wallet,
        Direction::Out,
        500,
        datetime!(2026-11-01 05:00 UTC),
        "Before",
    );
    // 31 October 11:00 UTC is already 1 November fourteen hours ahead: inside it there.
    let ahead = row(
        &wallet,
        Direction::Out,
        700,
        datetime!(2026-10-31 11:00 UTC),
        "Ahead",
    );
    let rows = [behind, ahead];

    // Ten hours behind, both rows fall on 31 October, so nothing is left in November.
    let west = report(
        std::slice::from_ref(&wallet),
        &rows,
        &[],
        NOVEMBER,
        minus_ten(),
    )
    .unwrap();
    let east = report(&[wallet], &rows, &[], NOVEMBER, offset!(+14)).unwrap();

    let labels = |made: &Report| -> Vec<String> {
        made.sections
            .iter()
            .flat_map(|section| section.rows.iter().map(|row| row.label.clone()))
            .collect()
    };
    assert!(west.sections.is_empty(), "{west:?}");
    assert_eq!(labels(&east), ["Ahead", "Before"]);
    assert_eq!(east.sections[0].rows[0].date, date!(2026 - 11 - 01));
    assert_eq!(
        east.sections[0].breakdown.spending.total,
        Money::new(1_200, GHS)
    );
}

#[test]
fn each_currency_has_its_own_section_and_none_is_empty() {
    let wallet = wallet();
    let dollars = Account {
        name: "Dollar account".to_owned(),
        currency: USD,
        opening_balance: Money::new(0, USD),
        ..account()
    };
    let unused = Account {
        name: "Naira".to_owned(),
        currency: Currency::parse("NGN").unwrap(),
        opening_balance: Money::new(0, Currency::parse("NGN").unwrap()),
        ..account()
    };
    let cedis = row(
        &wallet,
        Direction::Out,
        500,
        datetime!(2026-11-02 08:00 UTC),
        "Kenkey",
    );
    let usd = row(
        &dollars,
        Direction::In,
        10_000,
        datetime!(2026-11-03 08:00 UTC),
        "Invoice",
    );

    let made = report(
        &[wallet, dollars, unused],
        &[usd, cedis],
        &[],
        NOVEMBER,
        ACCRA,
    )
    .unwrap();

    let currencies: Vec<Currency> = made
        .sections
        .iter()
        .map(|it| it.breakdown.currency)
        .collect();
    assert_eq!(currencies, [GHS, USD]);
    assert_eq!(
        made.sections[1].breakdown.income.total,
        Money::new(10_000, USD)
    );
    assert_eq!(made.sections[0].breakdown.income.total, Money::new(0, GHS));
}

#[test]
fn transfers_are_listed_but_left_out_of_the_totals() {
    let wallet = wallet();
    let bank = Account {
        name: "GCB".to_owned(),
        ..account()
    };
    let [out, into] = transfer_pair();
    let out = Transaction {
        account_id: wallet.id,
        booked_at: datetime!(2026-11-05 08:00 UTC),
        ..out
    };
    let into = Transaction {
        account_id: bank.id,
        booked_at: datetime!(2026-11-05 08:00 UTC),
        ..into
    };
    let spend = row(
        &wallet,
        Direction::Out,
        500,
        datetime!(2026-11-06 08:00 UTC),
        "Kenkey",
    );

    let made = report(&[wallet, bank], &[out, into, spend], &[], NOVEMBER, ACCRA).unwrap();

    let section = &made.sections[0];
    assert_eq!(section.rows.iter().filter(|it| it.is_transfer).count(), 2);
    assert_eq!(section.breakdown.spending.total, Money::new(500, GHS));
    assert_eq!(section.breakdown.income.total, Money::new(0, GHS));
}

#[test]
fn the_totals_are_the_breakdowns_for_the_same_rows() {
    let wallet = wallet();
    let food = category();
    let rows = [
        Transaction {
            category_id: Some(food.id),
            ..row(
                &wallet,
                Direction::Out,
                1234,
                datetime!(2026-11-07 08:00 UTC),
                "Market",
            )
        },
        row(
            &wallet,
            Direction::In,
            50_000,
            datetime!(2026-11-08 08:00 UTC),
            "Salary",
        ),
        Transaction {
            category_id: Some(food.id),
            ..row(
                &wallet,
                Direction::In,
                200,
                datetime!(2026-11-09 08:00 UTC),
                "Refund",
            )
        },
    ];
    let categories = [food];

    let made = report(&[wallet], &rows, &categories, NOVEMBER, ACCRA).unwrap();
    let expected = breakdown(
        GHS,
        rows.iter(),
        &categories,
        NOVEMBER,
        ACCRA,
        BalanceBasis::Confirmed,
    )
    .unwrap();

    assert_eq!(made.sections[0].breakdown, expected);
}

#[test]
fn rows_carry_names_a_person_reads() {
    let wallet = wallet();
    let food = Category {
        name: "Food".to_owned(),
        ..category()
    };
    let groceries = Category {
        name: "Groceries".to_owned(),
        parent_id: Some(food.id),
        ..category()
    };
    let gone = Category {
        sync: mt_core::model::SyncMeta {
            deleted_at: Some(datetime!(2026-11-01 00:00 UTC)),
            ..sync()
        },
        ..category()
    };
    let at = datetime!(2026-11-10 08:00 UTC);
    let rows = [
        Transaction {
            category_id: Some(groceries.id),
            counterparty: Some("Melcom".to_owned()),
            note: Some("for the week".to_owned()),
            ..row(&wallet, Direction::Out, 100, at, "Shopping")
        },
        Transaction {
            category_id: Some(food.id),
            ..row(
                &wallet,
                Direction::Out,
                100,
                at + time::Duration::minutes(1),
                "Lunch",
            )
        },
        Transaction {
            category_id: Some(gone.id),
            ..row(
                &wallet,
                Direction::Out,
                100,
                at + time::Duration::minutes(2),
                "Old",
            )
        },
        Transaction {
            account_id: id::<AccountId>(),
            ..row(
                &wallet,
                Direction::Out,
                100,
                at + time::Duration::minutes(3),
                "Stray",
            )
        },
    ];

    let made = report(&[wallet], &rows, &[food, groceries, gone], NOVEMBER, ACCRA).unwrap();

    let listed = &made.sections[0].rows;
    assert_eq!(listed[0].category.as_deref(), Some("Food › Groceries"));
    assert_eq!(listed[0].counterparty.as_deref(), Some("Melcom"));
    assert_eq!(listed[0].note.as_deref(), Some("for the week"));
    assert_eq!(listed[0].account, "Wallet");
    assert_eq!(listed[1].category.as_deref(), Some("Food"));
    assert_eq!(
        listed[2].category, None,
        "a deleted category reads as uncategorised"
    );
    assert_eq!(listed[3].account, UNKNOWN_ACCOUNT);
}

// ------------------------------------------------------------------------------ CSV ----

#[test]
fn the_csv_has_a_header_and_one_line_per_row_with_money_in_and_out_apart() {
    let wallet = wallet();
    let [out, into] = transfer_pair();
    let rows = [
        row(
            &wallet,
            Direction::Out,
            1250,
            datetime!(2026-11-02 08:00 UTC),
            "Kenkey",
        ),
        row(
            &wallet,
            Direction::In,
            50_000,
            datetime!(2026-11-03 08:00 UTC),
            "Salary",
        ),
        Transaction {
            account_id: wallet.id,
            booked_at: datetime!(2026-11-04 08:00 UTC),
            ..out
        },
    ];
    drop(into);
    let made = report(&[wallet], &rows, &[], NOVEMBER, ACCRA).unwrap();

    let text = csv(&made);

    assert!(
        text.starts_with('\u{feff}'),
        "marked as UTF-8 for spreadsheets"
    );
    let lines: Vec<&str> = text.trim_start_matches('\u{feff}').split("\r\n").collect();
    assert_eq!(lines[0], CSV_HEADER);
    assert_eq!(lines[1], "2026-11-02,Wallet,Kenkey,,,,12.50,GHS,,");
    assert_eq!(lines[2], "2026-11-03,Wallet,Salary,,,500.00,,GHS,,");
    assert_eq!(lines[3], "2026-11-04,Wallet,To GCB,,,,20.00,GHS,yes,");
    assert_eq!(lines[4], "", "every line ends with CRLF");
    assert_eq!(lines.len(), 5);
}

#[test]
fn an_empty_report_is_a_csv_of_just_the_header() {
    let made = report(&[wallet()], &[], &[], NOVEMBER, ACCRA).unwrap();

    assert_eq!(csv(&made), format!("\u{feff}{CSV_HEADER}\r\n"));
}

#[test]
fn a_currency_without_minor_units_is_written_whole() {
    let cfa = Currency::parse("XOF").unwrap();
    let account = Account {
        currency: cfa,
        opening_balance: Money::new(0, cfa),
        ..wallet()
    };
    let spend = row(
        &account,
        Direction::Out,
        2500,
        datetime!(2026-11-02 08:00 UTC),
        "Attiéké",
    );

    let text = csv(&report(&[account], &[spend], &[], NOVEMBER, ACCRA).unwrap());

    assert!(
        text.contains("2026-11-02,Wallet,Attiéké,,,,2500,XOF,,"),
        "{text}"
    );
}

#[test]
fn text_is_quoted_when_it_must_be_and_never_runs_as_a_formula() {
    assert_eq!(text_cell("Kenkey"), "Kenkey");
    assert_eq!(text_cell("Rice, oil"), "\"Rice, oil\"");
    assert_eq!(text_cell("The \"big\" shop"), "\"The \"\"big\"\" shop\"");
    assert_eq!(text_cell("line one\nline two"), "\"line one\nline two\"");
    assert_eq!(
        text_cell("=HYPERLINK(\"http://x\")"),
        "\"'=HYPERLINK(\"\"http://x\"\")\""
    );
    assert_eq!(text_cell("+233 20 000 0000"), "'+233 20 000 0000");
    assert_eq!(text_cell("-refund"), "'-refund");
    assert_eq!(text_cell("@cmd"), "'@cmd");
    assert_eq!(text_cell("\tindented"), "'\tindented");
    assert_eq!(text_cell(""), "");
    assert_eq!(text_cell("Ama’s café ₵"), "Ama’s café ₵");
}
