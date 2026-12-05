//! Importing a statement into the inbox: what is staged, what is skipped, and what is kept.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{change_directly, raw_connection, spend, store, wallet};
use mt_core::enums::InboxSource;
use mt_core::ids::{AccountId, CategoryId};
use mt_core::ingest::csv::{self, AmountColumns, Delimiter, Mapping};
use mt_core::ingest::{DateFormat, Statement};
use mt_core::money::Currency;
use mt_store::{Imported, MOST_PROBLEMS_SHOWN, NewTransaction, StatementImport, Store, StoreError};
use tempfile::TempDir;
use time::UtcOffset;
use uuid::Uuid;

/// Date, description, signed amount, with a header.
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

fn ghs() -> Currency {
    Currency::parse("GHS").unwrap()
}

/// Reads `rows` (without the header) as a cedi CSV statement.
fn statement(rows: &[&str]) -> Statement {
    let mut text = String::from("Date,Description,Amount\n");
    for row in rows {
        text.push_str(row);
        text.push('\n');
    }
    csv::read(text.as_bytes(), &mapping(), ghs()).unwrap()
}

fn import_csv(
    store: &Store,
    account: AccountId,
    statement: &Statement,
) -> Result<Imported, StoreError> {
    store.import_statement(
        &StatementImport {
            account_id: account,
            source: InboxSource::Csv,
            file_name: Some("november.csv"),
            statement,
            mapping: Some(&mapping()),
        },
        &UtcOffset::UTC,
    )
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

/// One staged line as the file holds it.
#[derive(Debug, PartialEq, Eq)]
struct StoredLine {
    source: String,
    import_id: String,
    line_no: i64,
    origin_ref: Option<String>,
    account_id: String,
    direction: String,
    amount_minor: i64,
    booked_at: i64,
    label: String,
    category_id: Option<String>,
    status: String,
}

fn stored_lines(directory: &TempDir) -> Vec<StoredLine> {
    let connection = raw_connection(directory);
    let mut statement = connection
        .prepare(
            "SELECT source, import_id, line_no, origin_ref, account_id, direction, amount_minor,
                    booked_at, label, category_id, status
             FROM inbox_items ORDER BY booked_at, line_no",
        )
        .unwrap();
    statement
        .query_map([], |row| {
            Ok(StoredLine {
                source: row.get(0)?,
                import_id: row.get(1)?,
                line_no: row.get(2)?,
                origin_ref: row.get(3)?,
                account_id: row.get(4)?,
                direction: row.get(5)?,
                amount_minor: row.get(6)?,
                booked_at: row.get(7)?,
                label: row.get(8)?,
                category_id: row.get(9)?,
                status: row.get(10)?,
            })
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// 2026-11-03T00:00:00Z in milliseconds.
const NOV_3_MS: i64 = 1_793_664_000_000;
const DAY_MS: i64 = 86_400_000;

#[test]
fn a_statements_lines_wait_in_the_inbox_with_where_they_came_from() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();

    let imported = import_csv(
        &store,
        account.id,
        &statement(&[
            "2026-11-03,SHOPRITE OSU,-120.50",
            "2026-11-04,SALARY,2500.00",
        ]),
    )
    .unwrap();

    assert_eq!(
        imported,
        Imported {
            read: 2,
            added: 2,
            already_seen: 0,
            problem_count: 0,
            problems: Vec::new(),
        }
    );
    let lines = stored_lines(&directory);
    assert_eq!(lines.len(), 2);
    let (spent, earned) = (&lines[0], &lines[1]);
    assert_eq!(spent.source, "csv");
    assert_eq!(spent.import_id, earned.import_id, "one import, one id");
    assert!(Uuid::parse_str(&spent.import_id).is_ok());
    // Line 1 is the header.
    assert_eq!((spent.line_no, earned.line_no), (2, 3));
    assert_eq!(spent.origin_ref.as_deref(), Some("november.csv"));
    assert_eq!(spent.account_id, account.id.to_string());
    assert_eq!(
        (spent.direction.as_str(), spent.amount_minor),
        ("out", 12_050)
    );
    assert_eq!(
        (earned.direction.as_str(), earned.amount_minor),
        ("in", 250_000)
    );
    assert_eq!(spent.booked_at, NOV_3_MS);
    assert_eq!(spent.label, "SHOPRITE OSU");
    assert_eq!(spent.status, "pending");
    assert!(
        store.transactions().unwrap().is_empty(),
        "nothing reaches the ledger"
    );
}

#[test]
fn the_same_statement_imported_again_offers_nothing_new() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let november = statement(&[
        "2026-11-03,SHOPRITE OSU,-120.50",
        "2026-11-04,SALARY,2500.00",
    ]);
    import_csv(&store, account.id, &november).unwrap();

    let again = import_csv(&store, account.id, &november).unwrap();

    assert_eq!((again.read, again.added, again.already_seen), (2, 0, 2));
    assert_eq!(stored_lines(&directory).len(), 2);
}

#[test]
fn an_overlapping_statement_offers_only_the_lines_not_seen_before() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    import_csv(
        &store,
        account.id,
        &statement(&[
            "2026-11-03,SHOPRITE OSU,-120.50",
            "2026-11-04,SALARY,2500.00",
        ]),
    )
    .unwrap();

    let next = import_csv(
        &store,
        account.id,
        &statement(&["2026-11-04,SALARY,2500.00", "2026-11-05,ECG PREPAID,-50.00"]),
    )
    .unwrap();

    assert_eq!((next.read, next.added, next.already_seen), (2, 1, 1));
    let lines = stored_lines(&directory);
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[2].label, "ECG PREPAID");
    assert_ne!(
        lines[2].import_id, lines[0].import_id,
        "a second import is a new id"
    );
}

#[test]
fn two_identical_lines_in_one_statement_are_two_movements() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();

    let imported = import_csv(
        &store,
        account.id,
        &statement(&["2026-11-03,TROTRO,-5.00", "2026-11-03,TROTRO,-5.00"]),
    )
    .unwrap();

    assert_eq!(imported.added, 2);
    assert_eq!(stored_lines(&directory).len(), 2);
}

#[test]
fn the_same_line_in_another_account_is_a_different_movement() {
    let (store, directory) = store();
    let first = store.create_account(&wallet(0)).unwrap();
    let second = store.create_account(&wallet(0)).unwrap();
    let november = statement(&["2026-11-03,TROTRO,-5.00"]);

    import_csv(&store, first.id, &november).unwrap();
    let other = import_csv(&store, second.id, &november).unwrap();

    assert_eq!(other.added, 1);
    assert_eq!(stored_lines(&directory).len(), 2);
}

#[test]
fn each_line_is_proposed_the_category_its_payee_was_filed_under_before() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let food = category(&store, "Food & groceries");
    let account = store.create_account(&wallet(100_000)).unwrap();
    store
        .record_transaction(&NewTransaction {
            label: "SHOPRITE OSU".to_owned(),
            category_id: Some(food),
            ..spend(account.id, 500)
        })
        .unwrap();

    import_csv(
        &store,
        account.id,
        &statement(&[
            "2026-11-03,SHOPRITE OSU,-120.50",
            "2026-11-04,WAAKYE JOINT,-15.00",
        ]),
    )
    .unwrap();

    let lines = stored_lines(&directory);
    assert_eq!(lines[0].category_id, Some(food.to_string()));
    assert_eq!(
        lines[1].category_id, None,
        "a payee never seen is left for the person"
    );
}

#[test]
fn money_in_is_never_proposed_a_spending_category() {
    // The same payee can be paid and pay back. History of paying them must not file a refund
    // from them as spending.
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let food = category(&store, "Food & groceries");
    let account = store.create_account(&wallet(100_000)).unwrap();
    store
        .record_transaction(&NewTransaction {
            label: "SHOPRITE OSU".to_owned(),
            category_id: Some(food),
            ..spend(account.id, 500)
        })
        .unwrap();

    import_csv(
        &store,
        account.id,
        &statement(&["2026-11-03,SHOPRITE OSU,30.00"]),
    )
    .unwrap();

    let lines = stored_lines(&directory);
    assert_eq!(lines[0].direction, "in");
    assert_eq!(lines[0].category_id, None);
}

#[test]
fn a_broken_stored_rule_does_not_stop_an_import() {
    let (store, directory) = store();
    store.seed_categories().unwrap();
    let food = category(&store, "Food & groceries");
    let account = store.create_account(&wallet(0)).unwrap();
    let store = change_directly(
        store,
        &directory,
        &format!(
            "INSERT INTO category_rules (id, pattern, matched_field, category_id, priority,
                 is_regex, enabled, origin, created_at, updated_at, device_id)
             VALUES ('{}', '(unclosed', 'label', '{food}', 1, 1, 1, 'user', 0, 0, '{}');",
            Uuid::now_v7(),
            Uuid::now_v7()
        ),
    );

    let imported = import_csv(
        &store,
        account.id,
        &statement(&["2026-11-03,SHOPRITE,-1.00"]),
    )
    .unwrap();

    assert_eq!(imported.added, 1);
}

#[test]
fn the_mapping_is_kept_for_the_account_once_lines_are_staged() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    assert_eq!(store.import_mapping(account.id).unwrap(), None);

    import_csv(&store, account.id, &statement(&["2026-11-03,TROTRO,-5.00"])).unwrap();

    assert_eq!(store.import_mapping(account.id).unwrap(), Some(mapping()));
}

#[test]
fn a_later_mapping_replaces_the_earlier_one() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    import_csv(&store, account.id, &statement(&["2026-11-03,TROTRO,-5.00"])).unwrap();
    let with_payee = Mapping {
        counterparty: Some(1),
        ..mapping()
    };

    store
        .import_statement(
            &StatementImport {
                account_id: account.id,
                source: InboxSource::Csv,
                file_name: None,
                statement: &statement(&["2026-11-04,TROTRO,-5.00"]),
                mapping: Some(&with_payee),
            },
            &UtcOffset::UTC,
        )
        .unwrap();

    assert_eq!(store.import_mapping(account.id).unwrap(), Some(with_payee));
}

#[test]
fn a_mapping_that_read_nothing_is_not_kept() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let nothing = statement(&["not a date,TROTRO,-5.00"]);
    assert!(nothing.lines.is_empty());

    let imported = import_csv(&store, account.id, &nothing).unwrap();

    assert_eq!((imported.read, imported.problem_count), (0, 1));
    assert_eq!(store.import_mapping(account.id).unwrap(), None);
}

#[test]
fn every_problem_is_counted_and_the_first_hundred_listed_in_file_order() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let mut rows: Vec<String> = (0..105).map(|_| "not a date,X,-1.00".to_owned()).collect();
    rows.push("2026-11-03,TROTRO,-5.00".to_owned());
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();

    let imported = import_csv(&store, account.id, &statement(&rows)).unwrap();

    assert_eq!(imported.added, 1);
    assert_eq!(imported.problem_count, 105);
    assert_eq!(imported.problems.len(), MOST_PROBLEMS_SHOWN);
    let numbers: Vec<u32> = imported
        .problems
        .iter()
        .map(|problem| problem.line_no)
        .collect();
    let expected: Vec<u32> = (2..102).collect();
    assert_eq!(numbers, expected);
}

#[test]
fn a_statement_date_is_the_start_of_that_day_where_the_person_is() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let five_hours_behind = UtcOffset::from_hms(-5, 0, 0).unwrap();

    store
        .import_statement(
            &StatementImport {
                account_id: account.id,
                source: InboxSource::Csv,
                file_name: None,
                statement: &statement(&["2026-11-03,TROTRO,-5.00"]),
                mapping: None,
            },
            &five_hours_behind,
        )
        .unwrap();

    assert_eq!(
        stored_lines(&directory)[0].booked_at,
        NOV_3_MS + DAY_MS * 5 / 24
    );
}

#[test]
fn only_the_last_segment_of_a_file_name_is_kept() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();

    store
        .import_statement(
            &StatementImport {
                account_id: account.id,
                source: InboxSource::Csv,
                file_name: Some("/storage/emulated/0/Download/nov.csv"),
                statement: &statement(&["2026-11-03,TROTRO,-5.00"]),
                mapping: None,
            },
            &UtcOffset::UTC,
        )
        .unwrap();

    assert_eq!(
        stored_lines(&directory)[0].origin_ref.as_deref(),
        Some("nov.csv")
    );
}

#[test]
fn an_ofx_statement_is_staged_as_ofx() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();

    store
        .import_statement(
            &StatementImport {
                account_id: account.id,
                source: InboxSource::Ofx,
                file_name: Some("nov.ofx"),
                statement: &statement(&["2026-11-03,TROTRO,-5.00"]),
                mapping: None,
            },
            &UtcOffset::UTC,
        )
        .unwrap();

    assert_eq!(stored_lines(&directory)[0].source, "ofx");
}

#[test]
fn a_mapping_with_an_ofx_statement_is_refused() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();

    let error = store
        .import_statement(
            &StatementImport {
                account_id: account.id,
                source: InboxSource::Ofx,
                file_name: None,
                statement: &statement(&["2026-11-03,TROTRO,-5.00"]),
                mapping: Some(&mapping()),
            },
            &UtcOffset::UTC,
        )
        .unwrap_err();

    assert!(matches!(error, StoreError::Invalid { .. }), "{error:?}");
    assert!(stored_lines(&directory).is_empty());
}

#[test]
fn an_sms_is_not_a_statement() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();

    let error = store
        .import_statement(
            &StatementImport {
                account_id: account.id,
                source: InboxSource::Sms,
                file_name: None,
                statement: &statement(&["2026-11-03,TROTRO,-5.00"]),
                mapping: None,
            },
            &UtcOffset::UTC,
        )
        .unwrap_err();

    assert!(matches!(error, StoreError::Invalid { .. }), "{error:?}");
    assert!(stored_lines(&directory).is_empty());
}

#[test]
fn a_statement_in_another_currency_is_refused_whole() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let dollars = csv::read(
        b"Date,Description,Amount\n2026-11-03,AMAZON,-20.00\n",
        &mapping(),
        Currency::parse("USD").unwrap(),
    )
    .unwrap();

    let error = import_csv(&store, account.id, &dollars).unwrap_err();

    match error {
        StoreError::Invalid { reason, .. } => {
            assert!(reason.contains("USD") && reason.contains("GHS"), "{reason}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert!(stored_lines(&directory).is_empty());
    assert_eq!(store.import_mapping(account.id).unwrap(), None);
}

#[test]
fn an_account_that_does_not_exist_is_not_found() {
    let (store, _directory) = store();

    let error = import_csv(
        &store,
        AccountId::from(Uuid::now_v7()),
        &statement(&["2026-11-03,TROTRO,-5.00"]),
    )
    .unwrap_err();

    assert!(matches!(error, StoreError::NotFound { .. }), "{error:?}");
}

#[test]
fn an_empty_statement_stages_nothing_and_is_not_an_error() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();

    let imported = import_csv(&store, account.id, &Statement::default()).unwrap();

    assert_eq!(
        (imported.read, imported.added, imported.problem_count),
        (0, 0, 0)
    );
    assert!(stored_lines(&directory).is_empty());
}

#[test]
fn the_screens_hear_of_new_lines_and_not_of_an_import_that_added_none() {
    let (store, _directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let november = statement(&["2026-11-03,TROTRO,-5.00"]);

    let before = store.revision();
    import_csv(&store, account.id, &november).unwrap();
    let after_first = store.revision();
    import_csv(&store, account.id, &november).unwrap();

    assert!(after_first > before, "new lines were not announced");
    assert_eq!(
        store.revision(),
        after_first,
        "an import that added nothing was announced"
    );
}

#[test]
fn a_stored_mapping_this_build_cannot_read_is_reported_not_ignored() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let store = change_directly(
        store,
        &directory,
        &format!(
            "INSERT INTO import_mappings (account_id, mapping, updated_at)
             VALUES ('{}', '{{\"delimiter\":\"comma\"}}', 0);",
            account.id
        ),
    );

    let error = store.import_mapping(account.id).unwrap_err();

    assert!(
        matches!(
            error,
            StoreError::UnreadableRow {
                column: "mapping",
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn a_stored_mapping_the_core_refuses_is_reported_not_used() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let same_column_twice = Mapping {
        amount: AmountColumns::Split {
            money_in: 2,
            money_out: 2,
        },
        ..mapping()
    };
    let store = change_directly(
        store,
        &directory,
        &format!(
            "INSERT INTO import_mappings (account_id, mapping, updated_at) VALUES ('{}', '{}', 0);",
            account.id,
            serde_json::to_string(&same_column_twice).unwrap()
        ),
    );

    let error = store.import_mapping(account.id).unwrap_err();

    assert!(
        matches!(
            error,
            StoreError::UnreadableRow {
                column: "mapping",
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn an_unusable_mapping_refuses_the_import_and_stages_nothing() {
    let (store, directory) = store();
    let account = store.create_account(&wallet(0)).unwrap();
    let date_is_amount = Mapping {
        amount: AmountColumns::Signed { column: 0 },
        ..mapping()
    };

    let error = store
        .import_statement(
            &StatementImport {
                account_id: account.id,
                source: InboxSource::Csv,
                file_name: None,
                statement: &statement(&["2026-11-03,TROTRO,-5.00"]),
                mapping: Some(&date_is_amount),
            },
            &UtcOffset::UTC,
        )
        .unwrap_err();

    assert!(matches!(error, StoreError::Invalid { .. }), "{error:?}");
    assert!(
        stored_lines(&directory).is_empty(),
        "the lines were not rolled back"
    );
}
