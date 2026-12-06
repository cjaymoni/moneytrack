//! Statement import and the review inbox: reading a CSV or OFX file the person picked,
//! staging its lines, and accepting, merging or rejecting them.
//!
//! Reading the file is `mt-core`'s `ingest` and staging is `mt-store`'s; this module carries
//! the bytes and the person's choices across, and checks the one thing only it can — that
//! the zone table the platform built covers every date in the statement.

use mt_core::enums::InboxSource as CoreInboxSource;
use mt_core::ids::{AccountId, CategoryId, InboxItemId, TxId};
use mt_core::ingest::csv::{self, AmountColumns, Mapping};
use mt_core::ingest::{IngestError, Statement, ofx};
use mt_store::{Acceptance, Imported, Inbox, InboxCount, InboxLine, StatementImport};

use crate::dto::{CandidateDto, TransactionDto};
use crate::enums::{CsvDateFormat, CsvDelimiter, DuplicateSignal, InboxSource};
use crate::error::BridgeError;
use crate::scalar;
use crate::store::{Store, StoreError, blocking, transaction_out};
use crate::zone::{COVERAGE_MARGIN, ZoneDto};

/// Where the amount is in a CSV statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CsvAmountColumns {
    /// One column, negative for money out. A `DR` or `CR` beside the number also counts.
    Signed {
        /// The column, counting from 0.
        column: u16,
    },
    /// Two columns, one filled per line.
    Split {
        /// The column money in is printed in.
        money_in: u16,
        /// The column money out is printed in, with or without a minus sign.
        money_out: u16,
    },
}

/// Which column of a CSV statement holds what. Columns count from 0.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CsvMappingDto {
    /// What separates the cells.
    pub delimiter: CsvDelimiter,
    /// Lines above the header, or above the first movement if there is no header.
    pub skip_rows: u16,
    /// Whether the first line after the skipped ones names the columns.
    pub has_header: bool,
    /// The date column.
    pub date: u16,
    /// The order of day, month and year in it.
    pub date_format: CsvDateFormat,
    /// Where the amount is.
    pub amount: CsvAmountColumns,
    /// The description column.
    pub label: u16,
    /// The column naming who was paid, if the statement has one.
    pub counterparty: Option<u16>,
    /// The bank's reference for the movement, if the statement has one.
    pub reference: Option<u16>,
    /// The running balance after each movement, if the statement has one.
    pub balance: Option<u16>,
}

impl CsvMappingDto {
    /// Converts and validates.
    ///
    /// # Errors
    /// [`BridgeError::InvalidRow`] saying what is wrong with the mapping.
    pub fn to_core(&self) -> Result<Mapping, BridgeError> {
        let mapping = Mapping {
            delimiter: self.delimiter.into(),
            skip_rows: self.skip_rows,
            has_header: self.has_header,
            date: self.date,
            date_format: self.date_format.into(),
            amount: match self.amount {
                CsvAmountColumns::Signed { column } => AmountColumns::Signed { column },
                CsvAmountColumns::Split {
                    money_in,
                    money_out,
                } => AmountColumns::Split {
                    money_in,
                    money_out,
                },
            },
            label: self.label,
            counterparty: self.counterparty,
            reference: self.reference,
            balance: self.balance,
        };
        mapping
            .validate()
            .map_err(|error| BridgeError::invalid_row("csv mapping", error))?;
        Ok(mapping)
    }

    /// Renders a mapping outward.
    #[must_use]
    pub fn from_core(mapping: &Mapping) -> Self {
        Self {
            delimiter: mapping.delimiter.into(),
            skip_rows: mapping.skip_rows,
            has_header: mapping.has_header,
            date: mapping.date,
            date_format: mapping.date_format.into(),
            amount: match mapping.amount {
                AmountColumns::Signed { column } => CsvAmountColumns::Signed { column },
                AmountColumns::Split {
                    money_in,
                    money_out,
                } => CsvAmountColumns::Split {
                    money_in,
                    money_out,
                },
            },
            label: mapping.label,
            counterparty: mapping.counterparty,
            reference: mapping.reference,
            balance: mapping.balance,
        }
    }
}

/// The start of a CSV file split into cells, for choosing which column is which.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CsvPreviewDto {
    /// The delimiter the rows were split on: the one asked for, or the one guessed.
    pub delimiter: CsvDelimiter,
    /// The first rows, each a list of cells, shortened for display.
    pub rows: Vec<Vec<String>>,
    /// The mapping last used for this account, to start the form from.
    pub saved_mapping: Option<CsvMappingDto>,
}

/// Which kind of statement a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StatementFormat {
    /// A spreadsheet export, read through a column mapping.
    Csv,
    /// OFX, whose fields are defined, so no mapping is needed.
    Ofx,
}

/// A line of a statement that was left out, and why.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LineProblemDto {
    /// Where it was in the file, counting from 1.
    pub line_no: u32,
    /// Why, in words a person can act on.
    pub reason: String,
}

/// What an import did.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImportedDto {
    /// Lines read from the file cleanly.
    pub read: u32,
    /// Lines new to the inbox.
    pub added: u32,
    /// Lines read but already seen in an earlier import.
    pub already_seen: u32,
    /// How many lines were left out, exactly.
    pub problem_count: u32,
    /// The first of them, in file order.
    pub problems: Vec<LineProblemDto>,
}

/// A ledger row a waiting line might be the same event as.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InboxSuspectDto {
    /// The row.
    pub transaction: TransactionDto,
    /// How strong the suspicion is, in basis points.
    pub score_bps: u16,
    /// True only when both carry the bank's own reference.
    pub certain: bool,
    /// Why.
    pub signals: Vec<DuplicateSignal>,
}

/// Another waiting line, from another import, that looks like the same movement.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InboxTwinDto {
    /// Its id.
    pub id: String,
    /// The file it came in.
    pub file_name: Option<String>,
    /// Where it was in that file.
    pub line_no: Option<u32>,
    /// What it says.
    pub label: String,
}

/// A line waiting for review.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InboxLineDto {
    /// The line's id.
    pub id: String,
    /// Where it came from.
    pub source: InboxSource,
    /// The file it came in, for a statement line.
    pub file_name: Option<String>,
    /// Where it was in that file, for a statement line.
    pub line_no: Option<u32>,
    /// What it says, with the category proposed when it arrived.
    pub candidate: CandidateDto,
    /// Rows already in the ledger it might be, strongest first.
    pub suspects: Vec<InboxSuspectDto>,
    /// Other waiting lines that look like the same movement. Accepting both would book it
    /// twice, so a screen should not accept a line with twins in bulk.
    pub twins: Vec<InboxTwinDto>,
}

/// The oldest waiting lines, and how many wait in all.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InboxDto {
    /// Every waiting line, including those not in `lines`.
    pub total: u32,
    /// The oldest of them.
    pub lines: Vec<InboxLineDto>,
}

/// How many lines wait for one account.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AccountWaitingDto {
    /// The account.
    pub account_id: String,
    /// Lines waiting for it.
    pub waiting: u32,
}

/// How many lines wait.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InboxCountDto {
    /// Every waiting line.
    pub total: u32,
    /// Per account, for the accounts with any.
    pub by_account: Vec<AccountWaitingDto>,
}

/// One line to accept, and where to file it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AcceptanceDto {
    /// The line.
    pub line_id: String,
    /// The category; absent leaves the row uncategorised.
    pub category_id: Option<String>,
}

#[uniffi::export(async_runtime = "tokio")]
impl Store {
    /// Splits the start of a CSV file into cells, for choosing which column is which, along
    /// with the mapping last used for this account. `delimiter` is guessed when absent.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a malformed id, [`StoreError::NotFound`] for an account
    /// that does not exist, [`StoreError::Invalid`] for a file that cannot be read at all, or
    /// [`StoreError::UnreadableRow`] for a saved mapping this build cannot use.
    pub async fn preview_csv(
        &self,
        account_id: String,
        content: Vec<u8>,
        delimiter: Option<CsvDelimiter>,
    ) -> Result<CsvPreviewDto, StoreError> {
        let account: AccountId = scalar::id("account_id", &account_id)?;
        let store = self.device();
        // Parsed on the blocking pool with the reads, like every other call's work.
        let (preview, saved) = blocking("preview a statement", move || {
            store.account(account)?;
            let saved = store.import_mapping(account)?;
            Ok((csv::preview(&content, delimiter.map(Into::into)), saved))
        })
        .await?;
        let preview = preview.map_err(refuse_file)?;
        Ok(CsvPreviewDto {
            delimiter: preview.delimiter.into(),
            rows: preview.rows,
            saved_mapping: saved.as_ref().map(CsvMappingDto::from_core),
        })
    }

    /// Reads a statement and puts its new lines in the inbox, each with a proposed category.
    ///
    /// A CSV statement needs `mapping`; an OFX statement must not have one. `zone` must cover
    /// every date in the statement, since each becomes the start of that day there. A CSV
    /// mapping that staged at least one line is kept as the account's default.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a malformed id, an unusable mapping, a missing or unwanted
    /// mapping, or a zone that does not cover the statement; [`StoreError::NotFound`] for an
    /// account that does not exist; [`StoreError::Invalid`] for a file that cannot be read at
    /// all; or a store error from staging.
    pub async fn import_statement(
        &self,
        account_id: String,
        file_name: Option<String>,
        format: StatementFormat,
        content: Vec<u8>,
        mapping: Option<CsvMappingDto>,
        zone: ZoneDto,
    ) -> Result<ImportedDto, StoreError> {
        let account: AccountId = scalar::id("account_id", &account_id)?;
        let mapping = mapping.as_ref().map(CsvMappingDto::to_core).transpose()?;
        let source = match (format, &mapping) {
            (StatementFormat::Csv, Some(_)) => CoreInboxSource::Csv,
            (StatementFormat::Ofx, None) => CoreInboxSource::Ofx,
            (StatementFormat::Csv, None) => {
                return Err(value(
                    "mapping",
                    "a CSV statement needs to be told which column is which",
                ));
            }
            (StatementFormat::Ofx, Some(_)) => {
                return Err(value("mapping", "an OFX statement needs no column mapping"));
            }
        };
        let table = zone.to_table()?;
        let store = self.device();
        let imported = blocking("import a statement", move || {
            let currency = store.account(account)?.currency;
            let statement = match &mapping {
                Some(mapping) => csv::read(&content, mapping, currency),
                None => ofx::read(&content, currency),
            };
            Ok(statement.map(|statement| (statement, mapping)))
        })
        .await?;
        let (statement, mapping) = imported.map_err(refuse_file)?;
        check_covers(&table, &statement)?;

        let store = self.device();
        let imported = blocking("import a statement", move || {
            store.import_statement(
                &StatementImport {
                    account_id: account,
                    source,
                    file_name: file_name.as_deref(),
                    statement: &statement,
                    mapping: mapping.as_ref(),
                },
                &table,
            )
        })
        .await?;
        Ok(imported_out(&imported))
    }

    /// The lines waiting for review, oldest first, each with the rows it might duplicate.
    ///
    /// # Errors
    /// A store error if a query fails or a row will not read back.
    pub async fn inbox(&self) -> Result<InboxDto, StoreError> {
        let store = self.device();
        let inbox = blocking("read the inbox", move || store.inbox()).await?;
        inbox_out(&inbox)
    }

    /// How many lines wait, in all and per account, without reading them.
    ///
    /// # Errors
    /// A store error if the query fails.
    pub async fn inbox_count(&self) -> Result<InboxCountDto, StoreError> {
        let store = self.device();
        let count = blocking("count the inbox", move || store.inbox_count()).await?;
        Ok(count_out(&count))
    }

    /// Accepts lines into the ledger, all or none, and returns the rows written in the order
    /// asked.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a malformed id, or a store error: a line or category that
    /// does not exist, a line already settled, a category of the other kind, or a payment the
    /// account already holds.
    pub async fn accept_lines(
        &self,
        lines: Vec<AcceptanceDto>,
    ) -> Result<Vec<TransactionDto>, StoreError> {
        let decisions = lines
            .iter()
            .map(|line| {
                Ok(Acceptance {
                    line: scalar::id::<InboxItemId>("line_id", &line.line_id)?,
                    category_id: scalar::optional_id::<CategoryId>(
                        "category_id",
                        line.category_id.as_ref(),
                    )?,
                })
            })
            .collect::<Result<Vec<_>, BridgeError>>()?;
        let store = self.device();
        let written =
            blocking("accept inbox lines", move || store.accept_lines(&decisions)).await?;
        written.iter().map(transaction_out).collect()
    }

    /// Settles a line as the same event as a row already in the ledger, marking the row as
    /// happened if it was still planned.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a malformed id, or a store error: a line or row that does
    /// not exist, a line already settled, or a row it cannot be.
    pub async fn merge_line(
        &self,
        line_id: String,
        transaction_id: String,
    ) -> Result<(), StoreError> {
        let line: InboxItemId = scalar::id("line_id", &line_id)?;
        let into: TxId = scalar::id("transaction_id", &transaction_id)?;
        let store = self.device();
        blocking("merge an inbox line", move || store.merge_line(line, into)).await
    }

    /// Settles a line as not worth recording.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a malformed id, or a store error: a line that does not exist
    /// or one already settled.
    pub async fn reject_line(&self, line_id: String) -> Result<(), StoreError> {
        let line: InboxItemId = scalar::id("line_id", &line_id)?;
        let store = self.device();
        blocking("reject an inbox line", move || store.reject_line(line)).await
    }
}

/// Refuses a statement with a date the zone table cannot place.
/// Whether a mapping's date column reads as dates, in its order, in a preview's rows.
///
/// The app starts the column form from the account's saved mapping only when this holds,
/// and guesses afresh otherwise, so a file laid out differently from last time is not
/// imported with every line refused. A mapping that is not valid fits no file, and is
/// answered `false` for the same reason.
#[uniffi::export]
#[must_use]
pub fn csv_dates_fit(rows: Vec<Vec<String>>, mapping: CsvMappingDto) -> bool {
    mapping
        .to_core()
        .is_ok_and(|mapping| csv::dates_fit(&rows, &mapping))
}

fn check_covers(table: &crate::zone::ZoneTable, statement: &Statement) -> Result<(), BridgeError> {
    let dates = statement.lines.iter().map(|line| line.booked_on);
    let (Some(earliest), Some(latest)) = (dates.clone().min(), dates.max()) else {
        return Ok(());
    };
    table.check_covers(
        "the statement's dates",
        earliest
            .midnight()
            .assume_utc()
            .saturating_sub(COVERAGE_MARGIN),
        latest
            .midnight()
            .assume_utc()
            .saturating_add(COVERAGE_MARGIN),
    )
}

/// A whole-file refusal, as the store reports it.
fn refuse_file(error: IngestError) -> StoreError {
    StoreError::Invalid {
        entity: "statement".to_owned(),
        reason: error.to_string(),
    }
}

fn value(field: &str, reason: &str) -> StoreError {
    StoreError::Value {
        reason: format!("{field}: {reason}"),
    }
}

/// A count, at the boundary's width.
fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn imported_out(imported: &Imported) -> ImportedDto {
    ImportedDto {
        read: count(imported.read),
        added: count(imported.added),
        already_seen: count(imported.already_seen),
        problem_count: count(imported.problem_count),
        problems: imported
            .problems
            .iter()
            .map(|problem| LineProblemDto {
                line_no: problem.line_no,
                reason: problem.problem.to_string(),
            })
            .collect(),
    }
}

fn inbox_out(inbox: &Inbox) -> Result<InboxDto, StoreError> {
    Ok(InboxDto {
        total: count(inbox.total),
        lines: inbox.lines.iter().map(line_out).collect::<Result<_, _>>()?,
    })
}

fn line_out(line: &InboxLine) -> Result<InboxLineDto, StoreError> {
    Ok(InboxLineDto {
        id: line.id.to_string(),
        source: line.source.into(),
        file_name: line.file_name.clone(),
        line_no: line.line_no,
        candidate: CandidateDto::from_core(&line.candidate)?,
        suspects: line
            .suspects
            .iter()
            .map(|suspect| {
                Ok(InboxSuspectDto {
                    transaction: transaction_out(&suspect.transaction)?,
                    score_bps: suspect.score_bps,
                    certain: suspect.certain,
                    signals: suspect
                        .signals
                        .iter()
                        .map(|signal| (*signal).into())
                        .collect(),
                })
            })
            .collect::<Result<_, StoreError>>()?,
        twins: line
            .twins
            .iter()
            .map(|twin| InboxTwinDto {
                id: twin.id.to_string(),
                file_name: twin.file_name.clone(),
                line_no: twin.line_no,
                label: twin.label.clone(),
            })
            .collect(),
    })
}

fn count_out(inbox: &InboxCount) -> InboxCountDto {
    InboxCountDto {
        total: count(inbox.total),
        by_account: inbox
            .by_account
            .iter()
            .map(|(account, waiting)| AccountWaitingDto {
                account_id: account.to_string(),
                waiting: count(*waiting),
            })
            .collect(),
    }
}
