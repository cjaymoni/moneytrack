//! Reading the inbox: what waits, in what order, and what each line might be a copy of.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{NOW, cedis, spend, store, wallet};
use mt_core::dedup::Signal;
use mt_core::enums::{Direction, InboxSource};
use mt_core::ids::{AccountId, CategoryId};
use mt_core::ingest::csv::{self, AmountColumns, Delimiter, Mapping};
use mt_core::ingest::{DateFormat, Statement};
use mt_core::money::Currency;
use mt_store::{INBOX_PAGE, NewTransaction, StatementImport, Store};
use time::UtcOffset;

fn mapping() -> Mapping {
    Mapping {
        delimiter: Delimiter::Comma,
        skip_rows: 0,
        has_header: true,
        date: 0,
        date_format: DateFormat::YearMonthDay,
        amount: AmountColumns::Signed { column: 2 },
        label: 1,
        counterparty: None,
        reference: None,
        balance: None,
    }
}

fn statement(rows: &[&str]) -> Statement {
    let mut text = String::from("Date,Description,Amount\n");
    for row in rows {
        text.push_str(row);
        text.push('\n');
    }
    csv::read(text.as_bytes(), &mapping(), Currency::parse("GHS").unwrap()).unwrap()
}

fn import(store: &Store, account: AccountId, file_name: &str, rows: &[&str]) {
    store
        .import_statement(
            &StatementImport {
                account_id: account,
                source: InboxSource::Csv,
                file_name: Some(file_name),
                statement: &statement(rows),
                mapping: None,
            },
            &UtcOffset::UTC,
        )
        .unwrap();
}

fn category(store: &Store, name: &str) -> CategoryId {
    store
        .categories()
        .unwrap()
        .into_iter()
        .find(|category| category.name == name)
        .unwrap_or_else(|| panic!("no starter called {name}"))
        .id
}

#[test]
fn an_empty_inbox_has_nothing_waiting() {
    let (store, _directory) = store();

    let inbox = store.inbox().unwrap();

    assert_eq!(inbox.total, 0);
    assert!(inbox.lines.is_empty());
    let count = store.inbox_count().unwrap();
    assert_eq!((count.total, count.by_account.len()), (0, 0));
}

#[test]
fn waiting_lines_come_oldest_first_with_where_they_came_from() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let food = category(&store, "Food & groceries");
    let account = store.create_account(&wallet(100_000)).unwrap();
    store
        .record_transaction(&NewTransaction {
            label: "SHOPRITE OSU".to_owned(),
            category_id: Some(food),
            booked_at: NOW - time::Duration::days(60),
            ..spend(account.id, 500)
        })
        .unwrap();
    // Exported newest first, as many banks do.
    import(
        &store,
        account.id,
        "nov.csv",
        &[
            "2026-11-05,SALARY,2500.00",
            "2026-11-03,SHOPRITE OSU,-120.50",
        ],
    );

    let inbox = store.inbox().unwrap();

    assert_eq!(inbox.total, 2);
    let labels: Vec<&str> = inbox
        .lines
        .iter()
        .map(|line| line.candidate.label.as_str())
        .collect();
    assert_eq!(labels, ["SHOPRITE OSU", "SALARY"]);
    let shoprite = &inbox.lines[0];
    assert_eq!(shoprite.source, InboxSource::Csv);
    assert_eq!(shoprite.file_name.as_deref(), Some("nov.csv"));
    assert_eq!(shoprite.line_no, Some(3));
    assert_eq!(shoprite.candidate.account_id, Some(account.id));
    assert_eq!(shoprite.candidate.direction, Direction::Out);
    assert_eq!(shoprite.candidate.amount, cedis(12_050));
    assert_eq!(shoprite.candidate.category_id, Some(food));
    assert!(shoprite.candidate.category_confidence_bps > 0);
    assert!(shoprite.suspects.is_empty() && shoprite.twins.is_empty());
}

#[test]
fn a_purchase_already_typed_by_hand_is_offered_as_the_same_payment() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    let typed = store
        .record_transaction(&spend(account.id, 12_050))
        .unwrap();
    // NOW is the 15th at 09:00; the statement line is the start of the 15th.
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-15,POS 4411 SHOPRITE,-120.50"],
    );

    let line = store.inbox().unwrap().lines.remove(0);

    assert_eq!(line.suspects.len(), 1);
    let suspect = &line.suspects[0];
    assert_eq!(suspect.transaction, typed);
    assert!(!suspect.certain, "only a shared bank reference is certain");
    assert!(suspect.signals.contains(&Signal::SameAmount));
    assert!(suspect.signals.contains(&Signal::SameAccount));
}

#[test]
fn a_row_typed_after_the_import_is_offered_on_the_next_read() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-15,POS 4411 SHOPRITE,-120.50"],
    );
    assert!(store.inbox().unwrap().lines[0].suspects.is_empty());

    let typed = store
        .record_transaction(&spend(account.id, 12_050))
        .unwrap();

    let line = store.inbox().unwrap().lines.remove(0);
    assert_eq!(line.suspects.len(), 1);
    assert_eq!(line.suspects[0].transaction.id, typed.id);
}

#[test]
fn a_different_amount_is_not_offered() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    store
        .record_transaction(&spend(account.id, 12_000))
        .unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-15,POS 4411 SHOPRITE,-120.50"],
    );

    assert!(store.inbox().unwrap().lines[0].suspects.is_empty());
}

#[test]
fn the_same_month_imported_twice_two_ways_shows_each_line_its_twin() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    // The bank describes the same purchase differently in its two exports, so the
    // fingerprints differ and both are staged.
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-03,SHOPRITE OSU,-120.50"],
    );
    import(
        &store,
        account.id,
        "nov-again.csv",
        &["2026-11-03,POS SHOPRITE OSU ACCRA,-120.50"],
    );

    let inbox = store.inbox().unwrap();

    assert_eq!(inbox.total, 2);
    let (first, second) = (&inbox.lines[0], &inbox.lines[1]);
    assert_eq!(first.twins.len(), 1);
    assert_eq!(first.twins[0].id, second.id);
    assert_eq!(
        first.twins[0].file_name.as_deref(),
        second.file_name.as_deref()
    );
    assert_eq!(first.twins[0].line_no, Some(2));
    assert_eq!(second.twins.len(), 1);
    assert_eq!(second.twins[0].id, first.id);
}

#[test]
fn two_identical_lines_of_one_statement_are_not_each_others_twins() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-03,TROTRO,-5.00", "2026-11-03,TROTRO,-5.00"],
    );

    let inbox = store.inbox().unwrap();

    assert_eq!(inbox.lines.len(), 2);
    assert!(inbox.lines.iter().all(|line| line.twins.is_empty()));
}

#[test]
fn a_long_inbox_returns_one_page_and_counts_the_rest() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    let rows: Vec<String> = (0..INBOX_PAGE + 5)
        .map(|n| format!("2026-11-03,SHOP {n},-{}.00", n + 1))
        .collect();
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    import(&store, account.id, "nov.csv", &rows);

    let inbox = store.inbox().unwrap();

    assert_eq!(inbox.total, INBOX_PAGE + 5);
    assert_eq!(inbox.lines.len(), INBOX_PAGE);
    // Same day, so file order decides.
    assert_eq!(inbox.lines[0].line_no, Some(2));
    assert_eq!(
        inbox.lines[INBOX_PAGE - 1].line_no,
        Some(u32::try_from(INBOX_PAGE).unwrap() + 1)
    );
}

#[test]
fn the_count_says_how_many_wait_for_each_account() {
    let (store, _directory) = store();
    let wallet_account = store.create_account(&wallet(0)).unwrap();
    let bank = store.create_account(&wallet(0)).unwrap();
    import(
        &store,
        wallet_account.id,
        "a.csv",
        &["2026-11-03,A,-1.00", "2026-11-04,B,-1.00"],
    );
    import(&store, bank.id, "b.csv", &["2026-11-03,C,-1.00"]);

    let count = store.inbox_count().unwrap();

    assert_eq!(count.total, 3);
    let mut expected = vec![(wallet_account.id, 2), (bank.id, 1)];
    expected.sort_by_key(|(id, _)| id.to_string());
    assert_eq!(count.by_account, expected);
}
