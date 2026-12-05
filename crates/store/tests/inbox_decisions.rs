//! Deciding about inbox lines: accepting them into the ledger, merging them into a row that is
//! already there, and rejecting them.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{cedis, change_directly, raw_connection, spend, store, wallet};
use mt_core::enums::{InboxSource, TxSource, TxStatus};
use mt_core::ids::{AccountId, CategoryId, InboxItemId, TxId};
use mt_core::ingest::csv::{self, AmountColumns, Delimiter, Mapping};
use mt_core::ingest::{DateFormat, Statement};
use mt_core::money::Currency;
use mt_store::{
    Acceptance, InboxLine, MOST_ACCEPTED, NewTransaction, StatementImport, Store, StoreError,
};
use tempfile::TempDir;
use time::UtcOffset;
use uuid::Uuid;

/// Date, description, signed amount, bank reference, payee.
fn mapping() -> Mapping {
    Mapping {
        delimiter: Delimiter::Comma,
        skip_rows: 0,
        has_header: true,
        date: 0,
        date_format: DateFormat::YearMonthDay,
        amount: AmountColumns::Signed { column: 2 },
        label: 1,
        counterparty: Some(4),
        reference: Some(3),
        balance: None,
    }
}

fn statement(rows: &[&str]) -> Statement {
    let mut text = String::from("Date,Description,Amount,Reference,Payee\n");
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

fn waiting(store: &Store) -> Vec<InboxLine> {
    store.inbox().unwrap().lines
}

fn line_labelled(store: &Store, label: &str) -> InboxLine {
    waiting(store)
        .into_iter()
        .find(|line| line.candidate.label == label)
        .unwrap_or_else(|| panic!("no waiting line {label}"))
}

fn accept(
    store: &Store,
    line: InboxItemId,
    category_id: Option<CategoryId>,
) -> Result<Vec<mt_core::model::Transaction>, StoreError> {
    store.accept_lines(&[Acceptance { line, category_id }])
}

fn status_of(directory: &TempDir, line: InboxItemId) -> String {
    raw_connection(directory)
        .query_row(
            "SELECT status FROM inbox_items WHERE id = ?1",
            [line.to_string()],
            |row| row.get(0),
        )
        .unwrap()
}

fn rule_count(directory: &TempDir) -> i64 {
    raw_connection(directory)
        .query_row(
            "SELECT count(*) FROM category_rules WHERE deleted_at IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

fn invalid_reason(error: StoreError) -> String {
    match error {
        StoreError::Invalid { reason, .. } => reason,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------- accepting ----

#[test]
fn an_accepted_line_becomes_a_row_and_leaves_the_inbox() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let food = category(&store, "Food & groceries");
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-03,POS 4411,-120.50,REF-1,Shoprite Osu"],
    );
    let line = waiting(&store).remove(0);

    let written = accept(&store, line.id, Some(food)).unwrap();

    assert_eq!(written.len(), 1);
    let row = &written[0];
    assert_eq!(row.account_id, account.id);
    assert_eq!(row.amount, cedis(12_050));
    assert_eq!(row.category_id, Some(food));
    assert_eq!(row.label, "POS 4411");
    assert_eq!(row.counterparty.as_deref(), Some("Shoprite Osu"));
    assert_eq!(row.status, TxStatus::Confirmed);
    assert_eq!(row.source, TxSource::Csv);
    assert_eq!(row.external_id.as_deref(), Some("REF-1"));
    let source_ref = row.source_ref.as_deref().unwrap();
    assert!(
        source_ref.starts_with("import:") && source_ref.ends_with(":2"),
        "{source_ref}"
    );
    assert_eq!(store.transactions().unwrap(), written);
    assert!(waiting(&store).is_empty());
    assert_eq!(store.inbox_count().unwrap().total, 0);
    assert_eq!(status_of(&directory, line.id), "accepted");
}

#[test]
fn a_line_dated_after_now_goes_in_as_planned() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    // NOW is 2026-11-15.
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-20,STANDING ORDER,-50.00,,"],
    );

    let written = accept(&store, waiting(&store)[0].id, None).unwrap();

    assert_eq!(written[0].status, TxStatus::Pending);
    assert_eq!(written[0].category_id, None);
}

#[test]
fn several_lines_are_accepted_together_in_the_order_asked() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &[
            "2026-11-03,A,-1.00,,",
            "2026-11-04,B,-2.00,,",
            "2026-11-05,C,-3.00,,",
        ],
    );
    let lines = waiting(&store);

    let written = store
        .accept_lines(&[
            Acceptance {
                line: lines[2].id,
                category_id: None,
            },
            Acceptance {
                line: lines[0].id,
                category_id: None,
            },
        ])
        .unwrap();

    let labels: Vec<&str> = written.iter().map(|row| row.label.as_str()).collect();
    assert_eq!(labels, ["C", "A"]);
    assert_eq!(waiting(&store).len(), 1);
}

#[test]
fn filing_a_payee_differently_from_the_proposal_teaches_the_next_import() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let food = category(&store, "Food & groceries");
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-03,POS 4411,-120.50,,Shoprite Osu"],
    );
    assert_eq!(waiting(&store)[0].candidate.category_id, None);
    let rules_before = rule_count(&directory);

    accept(&store, waiting(&store)[0].id, Some(food)).unwrap();
    assert_eq!(rule_count(&directory), rules_before + 1);

    // A different description, so history alone cannot file it: only the learned rule can.
    import(
        &store,
        account.id,
        "dec.csv",
        &["2026-12-03,POS 9902,-80.00,,Shoprite Osu"],
    );
    assert_eq!(waiting(&store)[0].candidate.category_id, Some(food));
}

#[test]
fn accepting_what_was_proposed_teaches_nothing_new() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let food = category(&store, "Food & groceries");
    let account = store.create_account(&wallet(100_000)).unwrap();
    store
        .record_transaction(&NewTransaction {
            label: "POS 4411".to_owned(),
            category_id: Some(food),
            ..spend(account.id, 500)
        })
        .unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-03,POS 4411,-120.50,,Shoprite Osu"],
    );
    let line = waiting(&store).remove(0);
    assert_eq!(line.candidate.category_id, Some(food));
    let rules_before = rule_count(&directory);

    accept(&store, line.id, Some(food)).unwrap();

    assert_eq!(rule_count(&directory), rules_before);
}

#[test]
fn a_category_of_the_other_kind_refuses_the_whole_accept() {
    let (store, _directory) = store();
    store.seed_categories().unwrap();
    let food = category(&store, "Food & groceries");
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-03,SHOP,-1.00,,", "2026-11-04,SALARY,2500.00,,"],
    );
    let shop = line_labelled(&store, "SHOP");
    let salary = line_labelled(&store, "SALARY");

    let error = store
        .accept_lines(&[
            Acceptance {
                line: shop.id,
                category_id: Some(food),
            },
            Acceptance {
                line: salary.id,
                category_id: Some(food),
            },
        ])
        .unwrap_err();

    assert!(matches!(error, StoreError::Invalid { .. }), "{error:?}");
    assert!(
        store.transactions().unwrap().is_empty(),
        "the first line was written anyway"
    );
    assert_eq!(waiting(&store).len(), 2);
}

#[test]
fn a_category_that_does_not_exist_is_not_found() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(&store, account.id, "nov.csv", &["2026-11-03,SHOP,-1.00,,"]);

    let error = accept(
        &store,
        waiting(&store)[0].id,
        Some(CategoryId::from(Uuid::now_v7())),
    )
    .unwrap_err();

    assert!(matches!(error, StoreError::NotFound { .. }), "{error:?}");
    assert!(store.transactions().unwrap().is_empty());
}

#[test]
fn an_accept_names_one_to_five_hundred_distinct_lines() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(&store, account.id, "nov.csv", &["2026-11-03,SHOP,-1.00,,"]);
    let line = waiting(&store)[0].id;

    assert!(matches!(
        store.accept_lines(&[]),
        Err(StoreError::Invalid { .. })
    ));
    let twice = [
        Acceptance {
            line,
            category_id: None,
        },
        Acceptance {
            line,
            category_id: None,
        },
    ];
    assert!(invalid_reason(store.accept_lines(&twice).unwrap_err()).contains("twice"));
    let too_many: Vec<Acceptance> = (0..=MOST_ACCEPTED)
        .map(|_| Acceptance {
            line: InboxItemId::from(Uuid::now_v7()),
            category_id: None,
        })
        .collect();
    assert!(matches!(
        store.accept_lines(&too_many),
        Err(StoreError::Invalid { .. })
    ));
    assert_eq!(waiting(&store).len(), 1);
}

#[test]
fn a_line_that_does_not_exist_is_not_found() {
    let (store, _directory) = store();

    let error = accept(&store, InboxItemId::from(Uuid::now_v7()), None).unwrap_err();

    assert!(matches!(error, StoreError::NotFound { .. }), "{error:?}");
}

#[test]
fn a_line_accepted_already_says_so_rather_than_writing_it_twice() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(&store, account.id, "nov.csv", &["2026-11-03,SHOP,-1.00,,"]);
    let line = waiting(&store)[0].id;
    accept(&store, line, None).unwrap();

    let reason = invalid_reason(accept(&store, line, None).unwrap_err());

    assert!(
        reason.contains("line 2 of nov.csv has already been accepted"),
        "{reason}"
    );
    assert_eq!(store.transactions().unwrap().len(), 1);
}

#[test]
fn the_same_payment_already_in_the_account_by_its_bank_reference_is_refused() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-03,TRANSFER,-500.00,REF-9,"],
    );
    accept(&store, waiting(&store)[0].id, None).unwrap();
    // The same payment again, described differently in another export.
    import(
        &store,
        account.id,
        "nov.ofx.csv",
        &["2026-11-03,TRANSFER TO KOFI,-500.00,REF-9,"],
    );

    let reason = invalid_reason(accept(&store, waiting(&store)[0].id, None).unwrap_err());

    assert!(
        reason.contains("same bank reference and amount"),
        "{reason}"
    );
    assert!(reason.contains("TRANSFER TO KOFI"), "{reason}");
    assert_eq!(store.transactions().unwrap().len(), 1);
}

#[test]
fn a_levy_sharing_its_transfers_reference_goes_in_without_it() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-03,TRANSFER,-500.00,REF-9,"],
    );
    accept(&store, waiting(&store)[0].id, None).unwrap();
    import(
        &store,
        account.id,
        "levy.csv",
        &["2026-11-03,E-LEVY,-5.00,REF-9,"],
    );

    let written = accept(&store, waiting(&store)[0].id, None).unwrap();

    assert_eq!(
        written[0].external_id, None,
        "the account already holds REF-9"
    );
    assert_eq!(store.transactions().unwrap().len(), 2);
}

#[test]
fn a_row_merged_from_a_line_is_known_by_that_lines_reference() {
    // A transfer typed by hand carries no reference. Once a statement line with REF-9 is
    // marked as that transfer, another copy of the line must still be caught.
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    let typed = store
        .record_transaction(&spend(account.id, 50_000))
        .unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-15,TRANSFER,-500.00,REF-9,"],
    );
    store.merge_line(waiting(&store)[0].id, typed.id).unwrap();
    import(
        &store,
        account.id,
        "again.csv",
        &["2026-11-15,TRANSFER TO KOFI,-500.00,REF-9,"],
    );

    let reason = invalid_reason(accept(&store, waiting(&store)[0].id, None).unwrap_err());

    assert!(
        reason.contains("same bank reference and amount"),
        "{reason}"
    );
}

#[test]
fn a_line_is_never_offered_a_row_another_line_of_its_statement_became() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-03,TROTRO,-5.00,,", "2026-11-03,TROTRO,-5.00,,"],
    );
    let first = waiting(&store)[0].id;
    accept(&store, first, None).unwrap();

    let other = waiting(&store).remove(0);

    assert!(other.suspects.is_empty(), "{:?}", other.suspects);
}

#[test]
fn the_screens_hear_of_an_accept() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(&store, account.id, "nov.csv", &["2026-11-03,SHOP,-1.00,,"]);
    let before = store.revision();

    accept(&store, waiting(&store)[0].id, None).unwrap();

    assert!(store.revision() > before);
}

// ------------------------------------------------------------------------------ merging ----

#[test]
fn a_line_merged_into_a_typed_row_adds_nothing_and_leaves_the_inbox() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    let typed = store
        .record_transaction(&spend(account.id, 12_050))
        .unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-15,POS SHOPRITE,-120.50,,"],
    );
    let line = waiting(&store).remove(0);
    assert_eq!(line.suspects[0].transaction.id, typed.id);

    store.merge_line(line.id, typed.id).unwrap();

    assert_eq!(store.transactions().unwrap(), vec![typed]);
    assert!(waiting(&store).is_empty());
    assert_eq!(status_of(&directory, line.id), "merged");
}

#[test]
fn merging_into_a_planned_row_marks_it_as_happened() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    let planned = store
        .record_transaction(&NewTransaction {
            status: TxStatus::Pending,
            label: "Rent".to_owned(),
            ..spend(account.id, 150_000)
        })
        .unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-15,RENT NOV,-1500.00,,"],
    );

    store.merge_line(waiting(&store)[0].id, planned.id).unwrap();

    let row = store.transactions().unwrap().remove(0);
    assert_eq!(row.id, planned.id);
    assert_eq!(row.status, TxStatus::Confirmed);
}

#[test]
fn a_line_cannot_be_merged_into_a_row_it_cannot_be() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    let other_account = store.create_account(&wallet(100_000)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-15,SHOP,-120.50,,"],
    );
    let line = waiting(&store)[0].id;
    let cheaper = store
        .record_transaction(&spend(account.id, 12_000))
        .unwrap();
    let elsewhere = store
        .record_transaction(&spend(other_account.id, 12_050))
        .unwrap();
    let income = store
        .record_transaction(&NewTransaction {
            direction: mt_core::enums::Direction::In,
            ..spend(account.id, 12_050)
        })
        .unwrap();

    for (row, why) in [
        (cheaper.id, "different amount"),
        (elsewhere.id, "different account"),
        (income.id, "the other way"),
    ] {
        let reason = invalid_reason(store.merge_line(line, row).unwrap_err());
        assert!(reason.contains(why), "{reason}");
    }
    assert_eq!(waiting(&store).len(), 1);
}

#[test]
fn a_line_cannot_be_merged_into_a_row_another_line_of_its_statement_became() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-03,TROTRO,-5.00,,", "2026-11-03,TROTRO,-5.00,,"],
    );
    let lines = waiting(&store);
    let row = accept(&store, lines[0].id, None).unwrap().remove(0);

    let reason = invalid_reason(store.merge_line(lines[1].id, row.id).unwrap_err());

    assert!(
        reason.contains("two lines of one statement are two movements"),
        "{reason}"
    );
}

#[test]
fn two_lines_of_one_statement_cannot_both_be_merged_into_one_row() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    let typed = store.record_transaction(&spend(account.id, 500)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-15,TROTRO,-5.00,,", "2026-11-15,TROTRO,-5.00,,"],
    );
    let lines = waiting(&store);
    store.merge_line(lines[0].id, typed.id).unwrap();

    let other = waiting(&store).remove(0);
    assert!(
        other.suspects.is_empty(),
        "the claimed row is still offered"
    );
    let reason = invalid_reason(store.merge_line(other.id, typed.id).unwrap_err());
    assert!(
        reason.contains("two lines of one statement are two movements"),
        "{reason}"
    );
}

#[test]
fn a_planned_transfer_is_not_marked_as_happened_one_side_at_a_time() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    let planned = store
        .record_transaction(&NewTransaction {
            status: TxStatus::Pending,
            ..spend(account.id, 50_000)
        })
        .unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-15,TRANSFER,-500.00,,"],
    );
    let line = waiting(&store)[0].id;
    let store = change_directly(
        store,
        &directory,
        &format!(
            "UPDATE transactions SET transfer_id = '{}' WHERE id = '{}';",
            Uuid::now_v7(),
            planned.id
        ),
    );

    let reason = invalid_reason(store.merge_line(line, planned.id).unwrap_err());

    assert!(reason.contains("planned transfer"), "{reason}");
    assert_eq!(store.transactions().unwrap()[0].status, TxStatus::Pending);
}

#[test]
fn merging_into_a_row_or_from_a_line_that_does_not_exist_is_not_found() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    let typed = store.record_transaction(&spend(account.id, 500)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-15,TROTRO,-5.00,,"],
    );
    let line = waiting(&store)[0].id;

    let no_row = store
        .merge_line(line, TxId::from(Uuid::now_v7()))
        .unwrap_err();
    let no_line = store
        .merge_line(InboxItemId::from(Uuid::now_v7()), typed.id)
        .unwrap_err();

    assert!(matches!(no_row, StoreError::NotFound { .. }), "{no_row:?}");
    assert!(
        matches!(no_line, StoreError::NotFound { .. }),
        "{no_line:?}"
    );
    assert_eq!(waiting(&store).len(), 1);
}

#[test]
fn a_line_merged_already_says_so() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    let typed = store.record_transaction(&spend(account.id, 500)).unwrap();
    import(
        &store,
        account.id,
        "nov.csv",
        &["2026-11-15,TROTRO,-5.00,,"],
    );
    let line = waiting(&store)[0].id;
    store.merge_line(line, typed.id).unwrap();

    let reason = invalid_reason(store.merge_line(line, typed.id).unwrap_err());

    assert!(reason.contains("already been merged"), "{reason}");
}

// ---------------------------------------------------------------------------- rejecting ----

#[test]
fn a_rejected_line_leaves_the_inbox_and_stays_rejected_on_the_next_import() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(&store, account.id, "nov.csv", &["2026-11-03,SHOP,-1.00,,"]);
    let line = waiting(&store)[0].id;

    store.reject_line(line).unwrap();
    assert!(waiting(&store).is_empty());
    import(&store, account.id, "nov.csv", &["2026-11-03,SHOP,-1.00,,"]);

    assert!(waiting(&store).is_empty());
    assert!(store.transactions().unwrap().is_empty());
    assert_eq!(status_of(&directory, line), "rejected");
}

#[test]
fn rejecting_twice_says_so_and_a_missing_line_is_not_found() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(&store, account.id, "nov.csv", &["2026-11-03,SHOP,-1.00,,"]);
    let line = waiting(&store)[0].id;
    store.reject_line(line).unwrap();

    let reason = invalid_reason(store.reject_line(line).unwrap_err());
    let missing = store
        .reject_line(InboxItemId::from(Uuid::now_v7()))
        .unwrap_err();

    assert!(reason.contains("already been rejected"), "{reason}");
    assert!(
        matches!(missing, StoreError::NotFound { .. }),
        "{missing:?}"
    );
}

#[test]
fn an_accepted_line_cannot_then_be_rejected() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(100_000)).unwrap();
    import(&store, account.id, "nov.csv", &["2026-11-03,SHOP,-1.00,,"]);
    let line = waiting(&store)[0].id;
    accept(&store, line, None).unwrap();

    let reason = invalid_reason(store.reject_line(line).unwrap_err());

    assert!(reason.contains("already been accepted"), "{reason}");
    assert_eq!(store.transactions().unwrap().len(), 1);
}
