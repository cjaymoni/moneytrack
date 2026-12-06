//! Importing a statement and reviewing the inbox, through the calls an app makes.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::sync::Arc;

use common::{account_input, london, money, transaction_input, uuid};
use mt_ffi::enums::{CsvDateFormat, CsvDelimiter, InboxSource, TxSource, TxStatus};
use mt_ffi::imports::{
    AcceptanceDto, CsvAmountColumns, CsvMappingDto, StatementFormat, csv_dates_fit,
};
use mt_ffi::store::{Store, StoreError, open_store};
use mt_ffi::zone::ZoneDto;
use tempfile::TempDir;

fn key() -> Vec<u8> {
    (0u8..32).collect()
}

async fn store() -> (Arc<Store>, TempDir) {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("ledger.db");
    let store = open_store(path.to_string_lossy().into_owned(), key())
        .await
        .unwrap();
    store.seed_categories().await.unwrap();
    (store, directory)
}

/// Date, description, signed amount, with a header.
fn mapping() -> CsvMappingDto {
    CsvMappingDto {
        delimiter: CsvDelimiter::Comma,
        skip_rows: 0,
        has_header: true,
        date: 0,
        date_format: CsvDateFormat::YearMonthDay,
        amount: CsvAmountColumns::Signed { column: 2 },
        label: 1,
        counterparty: None,
        reference: None,
        balance: None,
    }
}

fn csv(rows: &[&str]) -> Vec<u8> {
    let mut text = String::from("Date,Description,Amount\n");
    for row in rows {
        text.push_str(row);
        text.push('\n');
    }
    text.into_bytes()
}

const OFX: &str = "OFXHEADER:100\nDATA:OFXSGML\nVERSION:102\n\n\
<OFX><BANKMSGSRSV1><STMTTRNRS><STMTRS><CURDEF>GHS\n\
<BANKTRANLIST><DTSTART>20261101\n\
<STMTTRN><TRNTYPE>DEBIT<DTPOSTED>20261103<TRNAMT>-20.00<FITID>A1<NAME>SHOPRITE ACCRA MALL\n\
<STMTTRN><TRNTYPE>CREDIT<DTPOSTED>20261104<TRNAMT>500<FITID>A2<MEMO>Salary\n\
</BANKTRANLIST></STMTRS></STMTTRNRS></BANKMSGSRSV1></OFX>\n";

async fn import_csv(
    store: &Store,
    account_id: &str,
    rows: &[&str],
) -> Result<mt_ffi::imports::ImportedDto, StoreError> {
    store
        .import_statement(
            account_id.to_owned(),
            Some("november.csv".to_owned()),
            StatementFormat::Csv,
            csv(rows),
            Some(mapping()),
            ZoneDto::fixed(0),
        )
        .await
}

async fn category(store: &Store, name: &str) -> String {
    store
        .categories()
        .await
        .unwrap()
        .into_iter()
        .find(|category| category.name == name)
        .unwrap_or_else(|| panic!("no starter called {name}"))
        .id
}

// ------------------------------------------------------------------------------ preview ----

#[tokio::test]
async fn a_preview_guesses_the_delimiter_and_offers_the_mapping_last_used() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();

    let first = store
        .preview_csv(
            account.id.clone(),
            b"Date;Amount\n2026-11-03;5\n".to_vec(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(first.delimiter, CsvDelimiter::Semicolon);
    assert_eq!(first.rows[0], vec!["Date".to_owned(), "Amount".to_owned()]);
    assert_eq!(first.saved_mapping, None);

    import_csv(&store, &account.id, &["2026-11-03,TROTRO,-5.00"])
        .await
        .unwrap();
    let again = store
        .preview_csv(account.id.clone(), csv(&[]), Some(CsvDelimiter::Comma))
        .await
        .unwrap();
    assert_eq!(again.saved_mapping, Some(mapping()));
}

#[tokio::test]
async fn a_preview_refuses_a_bad_id_an_unknown_account_and_an_empty_file() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();

    assert!(matches!(
        store.preview_csv("nope".to_owned(), csv(&[]), None).await,
        Err(StoreError::Value { .. })
    ));
    assert!(matches!(
        store.preview_csv(uuid(99), csv(&[]), None).await,
        Err(StoreError::NotFound { .. })
    ));
    match store.preview_csv(account.id, Vec::new(), None).await {
        Err(StoreError::Invalid { entity, reason }) => {
            assert_eq!(entity, "statement");
            assert!(reason.contains("empty"), "{reason}");
        }
        other => panic!("expected the file refused, got {other:?}"),
    }
}

// ------------------------------------------------------------------------------- import ----

#[tokio::test]
async fn a_csv_statement_lands_in_the_inbox_with_where_it_came_from() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();

    let imported = import_csv(
        &store,
        &account.id,
        &["2026-11-03,TROTRO,-5.00", "2026-11-04,SALARY,900.00"],
    )
    .await
    .unwrap();
    assert_eq!(
        (imported.read, imported.added, imported.already_seen),
        (2, 2, 0)
    );
    assert_eq!(imported.problem_count, 0);

    let inbox = store.inbox().await.unwrap();
    assert_eq!(inbox.total, 2);
    let line = &inbox.lines[0];
    assert_eq!(line.source, InboxSource::Csv);
    assert_eq!(line.file_name.as_deref(), Some("november.csv"));
    assert_eq!(line.line_no, Some(2)); // The header is line 1.
    assert_eq!(
        line.candidate.account_id.as_deref(),
        Some(account.id.as_str())
    );
    assert_eq!(line.candidate.amount, money(500));
    assert_eq!(line.candidate.booked_at, "2026-11-03T00:00:00Z");
    assert_eq!(line.candidate.label, "TROTRO");
    assert!(line.suspects.is_empty() && line.twins.is_empty());

    let again = import_csv(&store, &account.id, &["2026-11-03,TROTRO,-5.00"])
        .await
        .unwrap();
    assert_eq!((again.added, again.already_seen), (0, 1));
}

#[tokio::test]
async fn lines_that_cannot_be_read_are_reported_by_line_and_the_rest_are_kept() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();

    let imported = import_csv(
        &store,
        &account.id,
        &["2026-11-03,TROTRO,-5.00", "yesterday,BREAD,-2.00"],
    )
    .await
    .unwrap();

    assert_eq!((imported.read, imported.added), (1, 1));
    assert_eq!(imported.problem_count, 1);
    assert_eq!(imported.problems[0].line_no, 3);
    assert!(
        imported.problems[0].reason.contains("yesterday"),
        "{}",
        imported.problems[0].reason
    );
}

#[tokio::test]
async fn an_ofx_statement_needs_no_mapping_and_keeps_the_banks_ids() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();

    let imported = store
        .import_statement(
            account.id,
            Some("nov.ofx".to_owned()),
            StatementFormat::Ofx,
            OFX.as_bytes().to_vec(),
            None,
            ZoneDto::fixed(0),
        )
        .await
        .unwrap();
    assert_eq!(imported.added, 2);

    let inbox = store.inbox().await.unwrap();
    assert_eq!(inbox.lines[0].source, InboxSource::Ofx);
    assert_eq!(inbox.lines[0].candidate.external_id.as_deref(), Some("A1"));
}

#[tokio::test]
async fn the_mapping_must_match_the_format() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();

    let without = store
        .import_statement(
            account.id.clone(),
            None,
            StatementFormat::Csv,
            csv(&["2026-11-03,TROTRO,-5.00"]),
            None,
            ZoneDto::fixed(0),
        )
        .await;
    assert!(
        matches!(without, Err(StoreError::Value { .. })),
        "{without:?}"
    );

    let with = store
        .import_statement(
            account.id.clone(),
            None,
            StatementFormat::Ofx,
            OFX.as_bytes().to_vec(),
            Some(mapping()),
            ZoneDto::fixed(0),
        )
        .await;
    assert!(matches!(with, Err(StoreError::Value { .. })), "{with:?}");

    let mut broken = mapping();
    broken.amount = CsvAmountColumns::Split {
        money_in: 2,
        money_out: 2,
    };
    let unusable = store
        .import_statement(
            account.id,
            None,
            StatementFormat::Csv,
            csv(&["2026-11-03,TROTRO,-5.00"]),
            Some(broken),
            ZoneDto::fixed(0),
        )
        .await;
    match unusable {
        Err(StoreError::Value { reason }) => {
            assert!(reason.contains("different columns"), "{reason}");
        }
        other => panic!("expected the mapping refused, got {other:?}"),
    }
    assert_eq!(store.inbox_count().await.unwrap().total, 0);
}

#[tokio::test]
async fn a_file_that_cannot_be_read_at_all_is_refused_as_a_whole() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();

    let not_ofx = store
        .import_statement(
            account.id.clone(),
            None,
            StatementFormat::Ofx,
            b"Date,Amount\n".to_vec(),
            None,
            ZoneDto::fixed(0),
        )
        .await;
    assert!(
        matches!(not_ofx, Err(StoreError::Invalid { ref entity, .. }) if entity == "statement"),
        "{not_ofx:?}"
    );

    let dollars = store
        .import_statement(
            account.id,
            None,
            StatementFormat::Ofx,
            OFX.replace("<CURDEF>GHS", "<CURDEF>USD").into_bytes(),
            None,
            ZoneDto::fixed(0),
        )
        .await;
    match dollars {
        Err(StoreError::Invalid { reason, .. }) => assert!(reason.contains("USD"), "{reason}"),
        other => panic!("expected the currency refused, got {other:?}"),
    }
}

#[tokio::test]
async fn an_import_into_an_account_that_does_not_exist_is_refused() {
    let (store, _directory) = store().await;

    let imported = import_csv(&store, &uuid(99), &["2026-11-03,TROTRO,-5.00"]).await;

    assert!(
        matches!(imported, Err(StoreError::NotFound { .. })),
        "{imported:?}"
    );
}

#[tokio::test]
async fn a_zone_table_must_cover_every_date_in_the_statement() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();

    let inside = store
        .import_statement(
            account.id.clone(),
            None,
            StatementFormat::Csv,
            csv(&["2026-07-03,TROTRO,-5.00"]),
            Some(mapping()),
            london(),
        )
        .await
        .unwrap();
    assert_eq!(inside.added, 1);
    // British summer time: the day began an hour before midnight UTC.
    assert_eq!(
        store.inbox().await.unwrap().lines[0].candidate.booked_at,
        "2026-07-02T23:00:00Z"
    );

    let outside = store
        .import_statement(
            account.id,
            None,
            StatementFormat::Csv,
            csv(&["2026-11-03,BREAD,-2.00", "2027-03-01,TROTRO,-5.00"]),
            Some(mapping()),
            london(),
        )
        .await;
    match outside {
        Err(StoreError::Value { reason }) => {
            assert!(reason.contains("statement"), "{reason}");
        }
        other => panic!("expected the zone refused, got {other:?}"),
    }
    assert_eq!(store.inbox_count().await.unwrap().total, 1);
}

// ------------------------------------------------------------------------------- review ----

#[tokio::test]
async fn accepting_a_line_writes_the_row_under_the_category_chosen() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();
    import_csv(&store, &account.id, &["2026-11-03,TROTRO,-5.00"])
        .await
        .unwrap();
    let line = store.inbox().await.unwrap().lines[0].id.clone();
    let transport = category(&store, "Transport").await;

    let written = store
        .accept_lines(vec![AcceptanceDto {
            line_id: line.clone(),
            category_id: Some(transport.clone()),
        }])
        .await
        .unwrap();

    let [row] = written.as_slice() else {
        panic!("expected one row, got {written:?}");
    };
    assert_eq!(row.category_id.as_deref(), Some(transport.as_str()));
    assert_eq!(row.amount, money(500));
    assert_eq!(row.source, TxSource::Csv);
    assert_eq!(row.status, TxStatus::Confirmed);
    assert_eq!(
        store.transactions_for_account(account.id).await.unwrap(),
        written
    );
    assert_eq!(store.inbox_count().await.unwrap().total, 0);

    let twice = store
        .accept_lines(vec![AcceptanceDto {
            line_id: line,
            category_id: None,
        }])
        .await;
    assert!(
        matches!(twice, Err(StoreError::Invalid { .. })),
        "{twice:?}"
    );
}

#[tokio::test]
async fn an_acceptance_with_a_malformed_id_is_refused_before_anything_is_written() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();
    import_csv(&store, &account.id, &["2026-11-03,TROTRO,-5.00"])
        .await
        .unwrap();
    let line = store.inbox().await.unwrap().lines[0].id.clone();

    let refused = store
        .accept_lines(vec![
            AcceptanceDto {
                line_id: line,
                category_id: None,
            },
            AcceptanceDto {
                line_id: "nope".to_owned(),
                category_id: None,
            },
        ])
        .await;

    assert!(
        matches!(refused, Err(StoreError::Value { .. })),
        "{refused:?}"
    );
    assert_eq!(store.inbox_count().await.unwrap().total, 1);
}

#[tokio::test]
async fn a_line_already_typed_in_is_offered_as_a_suspect_and_merges_into_it() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();
    let mut typed = transaction_input(&account.id, 500);
    typed.booked_at = "2026-11-03T08:00:00Z".to_owned();
    typed.label = "Trotro".to_owned();
    let typed = store.record_transaction(typed).await.unwrap();
    import_csv(&store, &account.id, &["2026-11-03,TROTRO,-5.00"])
        .await
        .unwrap();

    let line = store.inbox().await.unwrap().lines.remove(0);
    let [suspect] = line.suspects.as_slice() else {
        panic!("expected one suspect, got {:?}", line.suspects);
    };
    assert_eq!(suspect.transaction, typed);
    assert!(!suspect.certain);
    assert!(!suspect.signals.is_empty());

    store
        .merge_line(line.id.clone(), typed.id.clone())
        .await
        .unwrap();
    assert_eq!(store.inbox_count().await.unwrap().total, 0);
    assert_eq!(
        store.transactions_for_account(account.id).await.unwrap(),
        vec![typed.clone()]
    );

    let again = store.merge_line(line.id, typed.id).await;
    assert!(
        matches!(again, Err(StoreError::Invalid { .. })),
        "{again:?}"
    );
}

#[tokio::test]
async fn a_merge_or_rejection_naming_nothing_real_is_refused() {
    let (store, _directory) = store().await;

    assert!(matches!(
        store.merge_line("nope".to_owned(), uuid(1)).await,
        Err(StoreError::Value { .. })
    ));
    assert!(matches!(
        store.merge_line(uuid(1), "nope".to_owned()).await,
        Err(StoreError::Value { .. })
    ));
    assert!(matches!(
        store.reject_line(uuid(1)).await,
        Err(StoreError::NotFound { .. })
    ));
}

#[tokio::test]
async fn a_rejected_line_leaves_the_inbox_and_writes_nothing() {
    let (store, _directory) = store().await;
    let account = store.create_account(account_input(0)).await.unwrap();
    import_csv(&store, &account.id, &["2026-11-03,TROTRO,-5.00"])
        .await
        .unwrap();
    let line = store.inbox().await.unwrap().lines[0].id.clone();

    store.reject_line(line.clone()).await.unwrap();

    assert_eq!(store.inbox().await.unwrap().total, 0);
    assert!(
        store
            .transactions_for_account(account.id)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        store.reject_line(line).await,
        Err(StoreError::Invalid { .. })
    ));
}

#[tokio::test]
async fn the_count_says_how_many_wait_for_each_account() {
    let (store, _directory) = store().await;
    let wallet = store.create_account(account_input(0)).await.unwrap();
    let bank = store.create_account(account_input(0)).await.unwrap();
    import_csv(
        &store,
        &wallet.id,
        &["2026-11-03,TROTRO,-5.00", "2026-11-04,BREAD,-2.00"],
    )
    .await
    .unwrap();
    import_csv(&store, &bank.id, &["2026-11-05,FEE,-1.00"])
        .await
        .unwrap();

    let count = store.inbox_count().await.unwrap();

    assert_eq!(count.total, 3);
    let mut by_account: Vec<(String, u32)> = count
        .by_account
        .into_iter()
        .map(|entry| (entry.account_id, entry.waiting))
        .collect();
    by_account.sort();
    let mut expected = vec![(wallet.id, 2), (bank.id, 1)];
    expected.sort();
    assert_eq!(by_account, expected);
}

#[test]
fn a_saved_mapping_fits_only_a_file_whose_dates_it_reads() {
    let rows = |date: &str| {
        vec![
            vec![
                "Date".to_owned(),
                "Description".to_owned(),
                "Amount".to_owned(),
            ],
            vec![date.to_owned(), "TROTRO".to_owned(), "-5.00".to_owned()],
        ]
    };

    assert!(csv_dates_fit(rows("2026-11-03"), mapping()));
    assert!(!csv_dates_fit(rows("03/11/2026"), mapping()));
    let unusable = CsvMappingDto {
        amount: CsvAmountColumns::Signed { column: 0 },
        ..mapping()
    };
    assert!(
        !csv_dates_fit(rows("2026-11-03"), unusable),
        "a mapping reading the date as the amount fits no file"
    );
}
