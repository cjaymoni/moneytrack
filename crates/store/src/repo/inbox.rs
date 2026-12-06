//! The review inbox: statement lines waiting for a person to say what they are.
//!
//! Nothing here reaches the ledger by itself. A line is staged when its statement is
//! imported, and stays pending until the person accepts it (it becomes a row), merges it
//! into a row that is already there (it was that row), or rejects it. Each of those settles
//! it for good: the fingerprint stays, so the same line in a later import is not offered
//! again whichever way it was settled.
//!
//! Reading the file is `mt-core`'s `ingest`, done by the caller before anything here runs;
//! proposing a category is the core's ladder, over this device's own rules and history.

use std::collections::{HashMap, HashSet};

use mt_core::categorise::{self, Lesson};
use mt_core::dedup::{DuplicateIndex, MatchRules, Signal};
use mt_core::enums::{Direction, InboxSource, InboxStatus, MatchedField, TxSource, TxStatus};
use mt_core::ids::{AccountId, CategoryId, DeviceId, InboxItemId, TxId};
use mt_core::ingest::csv::Mapping;
use mt_core::ingest::{self, LineProblem, Staged, Statement};
use mt_core::model::{Candidate, SyncMeta, Transaction};
use mt_core::money::Money;
use mt_core::zone::Zone;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::change::Table;
use crate::error::StoreError;
use crate::open::Store;
use crate::repo::suggest::Ladder;
use crate::repo::{accounts, categories, mappings, sorting, transactions};
use crate::sql::{self, Reader};

/// The table, for error messages.
const ENTITY: &str = "inbox item";

/// How many line problems an import reports in detail. The count is always exact.
pub const MOST_PROBLEMS_SHOWN: usize = 100;

/// The longest file name kept.
const MOST_FILE_NAME_CHARS: usize = 200;

/// How many waiting lines one read of the inbox returns. The count of all of them comes back
/// too, so a screen can say how many more there are.
pub const INBOX_PAGE: usize = 200;

/// The most lines one accept may carry.
pub const MOST_ACCEPTED: usize = 500;

/// Prefix of the `source_ref` a row accepted from a statement carries:
/// `import:<import id>:<line>`.
const IMPORT_REF_PREFIX: &str = "import:";

/// The columns every read of a line selects.
const COLUMNS: &str = "id, source, origin_ref, import_id, line_no, account_id, direction,
     amount_minor, currency, booked_at, label, counterparty, category_id,
     category_confidence_bps, external_id, reported_balance_minor, status";

/// A statement the caller has read, on its way into the inbox.
#[derive(Debug, Clone, Copy)]
pub struct StatementImport<'a> {
    /// The account the person chose for it.
    pub account_id: AccountId,
    /// [`InboxSource::Csv`] or [`InboxSource::Ofx`]; nothing else is a statement.
    pub source: InboxSource,
    /// The file's name as the platform gave it, for showing beside its lines.
    pub file_name: Option<&'a str>,
    /// What `mt-core` read out of the file, in the account's currency.
    pub statement: &'a Statement,
    /// The column mapping it was read with, for a CSV statement. Kept as the account's
    /// default once the import has staged at least one line.
    pub mapping: Option<&'a Mapping>,
}

/// What an import did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    /// Lines read from the file cleanly.
    pub read: usize,
    /// Lines new to the inbox.
    pub added: usize,
    /// Lines read but already seen in an earlier import, whatever was decided about them.
    pub already_seen: usize,
    /// How many lines were left out, exactly.
    pub problem_count: usize,
    /// The first [`MOST_PROBLEMS_SHOWN`] of them, in file order.
    pub problems: Vec<LineProblem>,
}

impl Store {
    /// Puts a statement's new lines in the inbox, each with a proposed category.
    ///
    /// Every date is read as the start of that day in `zone`. A line already in the inbox —
    /// from an earlier import of the same statement, or the overlapping half of last month's
    /// — is left where it is, whatever was decided about it. All in one transaction, so a
    /// failure part way never leaves half a statement waiting.
    ///
    /// # Errors
    /// [`StoreError::Invalid`] for a source that is not a statement, a mapping with an OFX
    /// statement or one the core refuses, or a line in another currency from the account;
    /// [`StoreError::NotFound`] for an account that does not exist; or
    /// [`StoreError::Database`].
    pub fn import_statement<Z: Zone>(
        &self,
        import: &StatementImport<'_>,
        zone: &Z,
    ) -> Result<Imported, StoreError> {
        if !matches!(import.source, InboxSource::Csv | InboxSource::Ofx) {
            return Err(invalid(format!(
                "a statement is a CSV or OFX file, not `{}`",
                import.source
            )));
        }
        if import.mapping.is_some() && import.source != InboxSource::Csv {
            return Err(invalid(
                "a column mapping only describes a CSV statement".to_owned(),
            ));
        }
        let file_name = import.file_name.and_then(tidy_file_name);
        let now = sql::to_stored_precision(ENTITY, self.now())?;

        let mut connection = self.connection()?;
        let account = accounts::one(&connection, import.account_id)?;
        if let Some(other) = import
            .statement
            .lines
            .iter()
            .map(|line| line.amount.currency())
            .find(|currency| *currency != account.currency)
        {
            return Err(invalid(format!(
                "the statement is in {} and the account holds {}",
                other.code(),
                account.currency.code()
            )));
        }

        let mut staging = ingest::stage(import.statement, import.account_id, zone);
        let ladder = Ladder::read(&connection)?;
        for line in &mut staging.staged {
            let verdict = ladder.propose(
                &line.candidate.label,
                line.candidate.counterparty.as_deref(),
                line.candidate.direction,
            );
            categorise::apply(&mut line.candidate, verdict);
        }

        let arrival = Arrival {
            import_id: Uuid::now_v7(),
            source: import.source,
            file_name: file_name.as_deref(),
            now,
            device: self.device_id().to_string(),
        };
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin an import", &error))?;
        let mut added = 0;
        for line in &staging.staged {
            added += stage_line(&transaction, &arrival, line)?;
        }
        // Kept only once the lines it read are staged, so a failed import does not quietly
        // change what the form offers next time.
        if let Some(mapping) = import.mapping.filter(|_| !staging.staged.is_empty()) {
            mappings::save(&transaction, import.account_id, mapping, now)?;
        }
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit an import", &error))?;
        drop(connection);
        if added > 0 {
            self.published(&[Table::InboxItems])?;
        }

        let mut problems: Vec<LineProblem> = import
            .statement
            .problems
            .iter()
            .chain(&staging.problems)
            .cloned()
            .collect();
        problems.sort_by_key(|problem| problem.line_no);
        let problem_count = problems.len();
        problems.truncate(MOST_PROBLEMS_SHOWN);
        let read = staging.staged.len();
        Ok(Imported {
            read,
            added,
            already_seen: read.saturating_sub(added),
            problem_count,
            problems,
        })
    }
}

/// A line waiting for review, with what it might be a copy of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxLine {
    /// The line.
    pub id: InboxItemId,
    /// Where it came from.
    pub source: InboxSource,
    /// The file it came in, for a statement line.
    pub file_name: Option<String>,
    /// Where it was in that file, for a statement line.
    pub line_no: Option<u32>,
    /// What it says, with the category the ladder proposed when it arrived.
    pub candidate: Candidate,
    /// Rows already in the ledger it might be, strongest first.
    pub suspects: Vec<LineSuspect>,
    /// Other waiting lines, from other imports, that look like the same movement — the same
    /// month imported twice, say, as CSV and then as OFX. Accepting both would book it twice.
    pub twins: Vec<Twin>,
}

/// A ledger row a waiting line might be the same event as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineSuspect {
    /// The row.
    pub transaction: Transaction,
    /// How strong the suspicion is, in basis points.
    pub score_bps: u16,
    /// True only when both carry the bank's own reference. Still never merged without the
    /// person.
    pub certain: bool,
    /// Why.
    pub signals: Vec<Signal>,
}

/// Another waiting line that looks like the same movement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Twin {
    /// Its id.
    pub id: InboxItemId,
    /// The file it came in.
    pub file_name: Option<String>,
    /// Where it was in that file.
    pub line_no: Option<u32>,
    /// What it says.
    pub label: String,
}

/// The oldest waiting lines, and how many wait in all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inbox {
    /// Every waiting line, including those not in `lines`.
    pub total: usize,
    /// Up to [`INBOX_PAGE`] of them, oldest first.
    pub lines: Vec<InboxLine>,
}

/// How many lines wait, in all and per account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxCount {
    /// Every waiting line.
    pub total: usize,
    /// Per account, for the accounts with any, in account id order.
    pub by_account: Vec<(AccountId, usize)>,
}

impl Store {
    /// The lines waiting for review, oldest first, each with the rows it might duplicate.
    ///
    /// The duplicate check runs on every read rather than once at import. A line can become
    /// a duplicate after it arrives — the person types the same purchase by hand the next
    /// day, or a repeating row writes its planned instance — and a suspicion worked out at
    /// import would miss exactly those.
    ///
    /// # Errors
    /// [`StoreError::Database`] if a query fails, or [`StoreError::UnreadableRow`].
    pub fn inbox(&self) -> Result<Inbox, StoreError> {
        let connection = self.connection()?;
        let waiting = waiting(&connection)?;
        let total = count_waiting(&connection)?;
        let rules = MatchRules::default();
        let nearby = match window(&waiting, &rules) {
            Some((from, through)) => transactions::between(&connection, from, through)?,
            None => Vec::new(),
        };
        let imports: Vec<Uuid> = waiting.iter().filter_map(|row| row.import_id).collect();
        let claimed = claimed(&connection, &imports)?;
        drop(connection);

        let ledger = DuplicateIndex::build(&nearby);
        let by_id: HashMap<TxId, &Transaction> = nearby.iter().map(|row| (row.id, row)).collect();
        let stand_ins: Vec<Transaction> = waiting.iter().map(stand_in).collect();
        let waiting_index = DuplicateIndex::build(&stand_ins);
        let rows_by_id: HashMap<TxId, &Row> = waiting
            .iter()
            .map(|row| (TxId::from(*row.id.as_uuid()), row))
            .collect();

        let lines = waiting
            .iter()
            .map(|row| {
                let suspects = ledger
                    .suspects(&row.candidate, &rules)
                    .into_iter()
                    .filter_map(|suspect| {
                        let found = *by_id.get(&suspect.transaction)?;
                        let from_this_import = row.import_id.is_some_and(|import| {
                            came_from(found, import) || claimed.contains(&(import, found.id))
                        });
                        (!from_this_import).then(|| LineSuspect {
                            transaction: found.clone(),
                            score_bps: suspect.score_bps,
                            certain: suspect.is_certain(),
                            signals: suspect.signals,
                        })
                    })
                    .collect();
                let twins = waiting_index
                    .suspects(&row.candidate, &rules)
                    .into_iter()
                    .filter_map(|suspect| rows_by_id.get(&suspect.transaction).copied())
                    .filter(|other| other.import_id != row.import_id)
                    .map(|other| Twin {
                        id: other.id,
                        file_name: other.origin_ref.clone(),
                        line_no: other.line_no,
                        label: other.candidate.label.clone(),
                    })
                    .collect();
                InboxLine {
                    id: row.id,
                    source: row.source,
                    file_name: row.origin_ref.clone(),
                    line_no: row.line_no,
                    candidate: row.candidate.clone(),
                    suspects,
                    twins,
                }
            })
            .collect();
        Ok(Inbox { total, lines })
    }

    /// How many lines wait, without reading or matching any of them.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the query fails, or [`StoreError::UnreadableRow`].
    pub fn inbox_count(&self) -> Result<InboxCount, StoreError> {
        let connection = self.connection()?;
        let mut statement = connection
            .prepare(
                "SELECT account_id, count(*) FROM inbox_items
                 WHERE status = 'pending' AND deleted_at IS NULL AND account_id IS NOT NULL
                 GROUP BY account_id ORDER BY account_id",
            )
            .map_err(|error| StoreError::database("prepare the inbox count", &error))?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|error| StoreError::database("count the inbox", &error))?;
        let mut by_account = Vec::new();
        for row in rows {
            let (account, waiting) =
                row.map_err(|error| StoreError::database("read an inbox count", &error))?;
            let account = Uuid::parse_str(&account)
                .map(AccountId::from)
                .map_err(|error| StoreError::column(ENTITY, &account, "account_id", error))?;
            let waiting = usize::try_from(waiting)
                .map_err(|error| StoreError::column(ENTITY, account, "count", error))?;
            by_account.push((account, waiting));
        }
        drop(statement);
        Ok(InboxCount {
            total: count_waiting(&connection)?,
            by_account,
        })
    }
}

/// What a person decided about one line they are accepting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Acceptance {
    /// The line.
    pub line: InboxItemId,
    /// Where to file it; `None` leaves it uncategorised.
    pub category_id: Option<CategoryId>,
}

impl Store {
    /// Accepts lines into the ledger, each as a row, all in one transaction, and returns the
    /// rows written in the order asked.
    ///
    /// A row dated after now is the rare bank that posts a value date ahead, and stays
    /// planned until it comes. A choice of category that differs from the proposal leaves a
    /// rule behind for that payee, in the same transaction, so the next statement from them
    /// is filed the same way.
    ///
    /// An account holds a bank reference once. A line that is the same payment as one the
    /// ledger already knows by its reference is refused, naming both, so the person can mark
    /// it as the same payment instead; a line that only shares a reference — a transfer and
    /// the levy on it, a standing order's monthly mandate — goes in without it.
    ///
    /// # Errors
    /// [`StoreError::Invalid`] for no lines or too many, a line named twice, a line already
    /// settled, a category of the other kind, or a payment already in the ledger;
    /// [`StoreError::NotFound`] for a line, category or account that does not exist; or
    /// [`StoreError::Database`]. One refused line refuses them all.
    pub fn accept_lines(&self, decisions: &[Acceptance]) -> Result<Vec<Transaction>, StoreError> {
        if decisions.is_empty() || decisions.len() > MOST_ACCEPTED {
            return Err(invalid(format!("expected 1 to {MOST_ACCEPTED} lines")));
        }
        let mut seen = HashSet::with_capacity(decisions.len());
        if !decisions.iter().all(|decision| seen.insert(decision.line)) {
            return Err(invalid("the same line is listed twice".to_owned()));
        }
        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let device = self.device_id();

        let mut connection = self.connection()?;
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin accepting", &error))?;
        let ids: Vec<InboxItemId> = decisions.iter().map(|decision| decision.line).collect();
        let mut pending = pending(&transaction, &ids)?;
        // Read once for every line, then checked line by line in the order asked.
        let wanted: Vec<CategoryId> = decisions
            .iter()
            .filter_map(|decision| decision.category_id)
            .collect();
        let categories_named = categories::names_and_kinds(&transaction, &wanted)?;
        let accounts_used: Vec<AccountId> = pending
            .values()
            .filter_map(|row| row.candidate.account_id)
            .collect();
        let live_accounts = accounts::live_among(&transaction, &accounts_used)?;

        let mut lines = Vec::with_capacity(decisions.len());
        for decision in decisions {
            let row = pending
                .remove(&decision.line)
                .ok_or_else(|| not_found(decision.line))?;
            if let Some(category) = decision.category_id {
                categories::require_among(&categories_named, category, row.candidate.direction)?;
            }
            let account = account_of(&row)?;
            if !live_accounts.contains(&account) {
                return Err(StoreError::NotFound {
                    entity: "account",
                    id: account.to_string(),
                });
            }
            let ledger = ledger_row(&row, decision.category_id, device, now)?;
            lines.push(Accepting {
                row,
                ledger,
                category_id: decision.category_id,
            });
        }

        let known = references_in_ledger(&transaction, &lines)?;
        let movements: Vec<Movement> = lines.iter().map(Movement::of).collect();
        let kept = references_kept(&movements, &known, MatchRules::default().window)?;
        for (line, keeps) in lines.iter_mut().zip(kept) {
            if !keeps {
                line.ledger.external_id = None;
            }
        }

        let stamped = sql::millis_from_instant(ENTITY, now)?;
        for line in &lines {
            transactions::insert_accepted(&transaction, &line.ledger)?;
            settle(
                &transaction,
                line.row.id,
                Settled::Accepted(line.ledger.id),
                stamped,
                device,
            )?;
        }
        let lessons = distinct_lessons(
            lines
                .iter()
                .filter_map(|line| categorise::lesson(&line.row.candidate, line.category_id)),
        );
        for lesson in &lessons {
            sorting::learn(
                &transaction,
                lesson.matched_field,
                &lesson.pattern,
                lesson.category_id,
                now,
                device,
            )?;
        }
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit accepting", &error))?;
        drop(connection);

        let mut tables = vec![Table::Transactions, Table::InboxItems];
        if !lessons.is_empty() {
            tables.push(Table::CategoryRules);
        }
        self.published(&tables)?;
        Ok(lines.into_iter().map(|line| line.ledger).collect())
    }

    /// Settles a line as the same event as a row already in the ledger.
    ///
    /// The row must be one the line could be: in the same account, moving money the same
    /// way, for the same amount. A shared bank reference is not enough on its own — banks
    /// reuse one for a transfer and the charge on it, and merging the charge into the
    /// transfer would lose it. Nor can it be a row another line of the same statement became
    /// or was merged into: two identical fares on one statement are two fares, and merging
    /// both into one typed fare would lose one of them.
    ///
    /// When the row is still planned — a repeating row's next instance, say — the statement
    /// is the news that it happened, so it is marked as happened in the same transaction.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a line or row that does not exist,
    /// [`StoreError::Invalid`] for a line already settled, a row it cannot be, or a planned
    /// transfer, which is marked as happened as a pair; or [`StoreError::Database`].
    pub fn merge_line(&self, line: InboxItemId, into: TxId) -> Result<(), StoreError> {
        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let device = self.device_id();
        let mut connection = self.connection()?;
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin merging", &error))?;
        let row = pending(&transaction, &[line])?
            .remove(&line)
            .ok_or_else(|| not_found(line))?;
        let target = transactions::one(&transaction, into)?;

        if let Some(reason) = why_not_the_same(&row, &target) {
            return Err(invalid(reason.to_owned()));
        }
        if let Some(import) = row.import_id {
            if came_from(&target, import)
                || claimed(&transaction, &[import])?.contains(&(import, into))
            {
                return Err(invalid(
                    "another line of this statement is already that row; two lines of one \
                     statement are two movements"
                        .to_owned(),
                ));
            }
        }
        let confirms = target.status == TxStatus::Pending;
        if confirms && target.transfer_id.is_some() {
            return Err(invalid(
                "that row is a planned transfer between your own accounts; mark it as happened \
                 from the ledger, where both sides are settled together"
                    .to_owned(),
            ));
        }

        let stamped = sql::millis_from_instant(ENTITY, now)?;
        if confirms {
            transaction
                .execute(
                    "UPDATE transactions
                     SET status = 'confirmed', updated_at = max(updated_at + 1, ?2), device_id = ?3,
                         dirty = 1
                     WHERE id = ?1 AND deleted_at IS NULL",
                    rusqlite::params![into.to_string(), stamped, device.to_string()],
                )
                .map_err(|error| StoreError::database("confirm a merged row", &error))?;
        }
        settle(&transaction, line, Settled::Merged(into), stamped, device)?;
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit merging", &error))?;
        drop(connection);

        let mut tables = vec![Table::InboxItems];
        if confirms {
            tables.push(Table::Transactions);
        }
        self.published(&tables)
    }

    /// Settles a line as not a movement worth recording. Its fingerprint stays, so the same
    /// line in a later import is not offered again.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a line that does not exist, [`StoreError::Invalid`] for
    /// one already settled, or [`StoreError::Database`].
    pub fn reject_line(&self, line: InboxItemId) -> Result<(), StoreError> {
        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let device = self.device_id();
        let mut connection = self.connection()?;
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin rejecting", &error))?;
        if pending(&transaction, &[line])?.remove(&line).is_none() {
            return Err(not_found(line));
        }
        settle(
            &transaction,
            line,
            Settled::Rejected,
            sql::millis_from_instant(ENTITY, now)?,
            device,
        )?;
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit rejecting", &error))?;
        drop(connection);
        self.published(&[Table::InboxItems])
    }
}

/// A line being accepted: the line, the row it becomes, and where the person filed it.
struct Accepting {
    row: Row,
    ledger: Transaction,
    category_id: Option<CategoryId>,
}

/// How a line was settled.
#[derive(Debug, Clone, Copy)]
enum Settled {
    Accepted(TxId),
    Merged(TxId),
    Rejected,
}

/// Records how a line was settled. The caller has read it as pending inside the same
/// transaction; a count other than one means something else changed it, and is refused.
fn settle(
    connection: &rusqlite::Connection,
    line: InboxItemId,
    settled: Settled,
    stamped: i64,
    device: DeviceId,
) -> Result<(), StoreError> {
    let (status, transaction_id, duplicate_of) = match settled {
        Settled::Accepted(id) => (InboxStatus::Accepted, Some(id), None),
        Settled::Merged(id) => (InboxStatus::Merged, None, Some(id)),
        Settled::Rejected => (InboxStatus::Rejected, None, None),
    };
    let changed = connection
        .execute(
            "UPDATE inbox_items
             SET status = ?2, transaction_id = ?3, duplicate_of = ?4,
                 updated_at = max(updated_at, ?5), device_id = ?6
             WHERE id = ?1 AND status = 'pending' AND deleted_at IS NULL",
            rusqlite::params![
                line.to_string(),
                status.as_str(),
                transaction_id.map(|id| id.to_string()),
                duplicate_of.map(|id| id.to_string()),
                stamped,
                device.to_string(),
            ],
        )
        .map_err(|error| StoreError::database("settle an inbox line", &error))?;
    if changed != 1 {
        return Err(StoreError::Database {
            operation: "settle an inbox line".to_owned(),
            reason: format!("line {line} was read as waiting and then changed {changed} rows"),
        });
    }
    Ok(())
}

/// The named lines, read as waiting, inside the caller's transaction.
///
/// A line that exists but is already settled is refused with what happened to it: the
/// person pressed twice, or had the inbox open twice. A line that does not exist is simply
/// left out, and the caller reports it as not found.
fn pending(
    connection: &rusqlite::Connection,
    ids: &[InboxItemId],
) -> Result<HashMap<InboxItemId, Row>, StoreError> {
    let wanted: Vec<String> = ids.iter().map(ToString::to_string).collect();
    let wanted = serde_json::to_string(&wanted).map_err(|error| invalid(error.to_string()))?;
    let mut statement = connection
        .prepare(&format!(
            "SELECT {COLUMNS} FROM inbox_items
             WHERE deleted_at IS NULL AND id IN (SELECT value FROM json_each(?1))"
        ))
        .map_err(|error| StoreError::database("prepare the lines to decide on", &error))?;
    let rows = statement
        .query_map([wanted], |row| Ok(read(row)))
        .map_err(|error| StoreError::database("read the lines to decide on", &error))?;
    let mut found = HashMap::with_capacity(ids.len());
    for row in rows {
        let row =
            row.map_err(|error| StoreError::database("read a line to decide on", &error))??;
        if row.status != InboxStatus::Pending {
            return Err(invalid(format!(
                "{} has already been {}",
                describe(&row),
                row.status
            )));
        }
        found.insert(row.id, row);
    }
    Ok(found)
}

/// "line 12 of march.csv", or "that line" for one with no file.
fn describe(row: &Row) -> String {
    match (row.line_no, row.origin_ref.as_deref()) {
        (Some(line_no), Some(file)) => format!("line {line_no} of {file}"),
        (Some(line_no), None) => format!("line {line_no}"),
        _ => "that line".to_owned(),
    }
}

/// The account a line goes into. A statement line always names one; the schema says so.
fn account_of(row: &Row) -> Result<AccountId, StoreError> {
    row.candidate.account_id.ok_or_else(|| {
        StoreError::column(
            ENTITY,
            row.id,
            "account_id",
            "a line to accept names no account",
        )
    })
}

/// The ledger row an accepted line becomes.
fn ledger_row(
    row: &Row,
    category_id: Option<CategoryId>,
    device: DeviceId,
    now: OffsetDateTime,
) -> Result<Transaction, StoreError> {
    let candidate = &row.candidate;
    let source_ref = match (row.import_id, row.line_no) {
        (Some(import), Some(line_no)) => Some(format!("{IMPORT_REF_PREFIX}{import}:{line_no}")),
        _ => None,
    };
    let ledger = Transaction {
        id: TxId::from(Uuid::now_v7()),
        account_id: account_of(row)?,
        direction: candidate.direction,
        amount: candidate.amount,
        booked_at: candidate.booked_at,
        category_id,
        label: candidate.label.clone(),
        counterparty: candidate.counterparty.clone(),
        note: None,
        // A statement reports what has happened; one dated ahead of now stays planned until
        // it arrives.
        status: if candidate.booked_at <= now {
            TxStatus::Confirmed
        } else {
            TxStatus::Pending
        },
        source: tx_source(row.source),
        source_ref,
        external_id: candidate.external_id.clone(),
        recurring_id: None,
        transfer_id: None,
        counted: None,
        sync: SyncMeta {
            created_at: now,
            updated_at: now,
            deleted_at: None,
            device_id: device,
        },
    };
    ledger
        .validate()
        .map_err(|reason| StoreError::invalid("transaction", &reason))?;
    Ok(ledger)
}

/// Where an accepted row says it came from: the same source the line arrived by.
const fn tx_source(source: InboxSource) -> TxSource {
    match source {
        InboxSource::Sms => TxSource::Sms,
        InboxSource::Csv => TxSource::Csv,
        InboxSource::Ofx => TxSource::Ofx,
        InboxSource::Receipt => TxSource::Receipt,
    }
}

/// Why a ledger row cannot be the movement a line describes, if it cannot.
fn why_not_the_same(row: &Row, target: &Transaction) -> Option<&'static str> {
    let line = &row.candidate;
    if line.account_id != Some(target.account_id) {
        return Some("that row is in a different account");
    }
    if line.direction != target.direction {
        return Some("that row moves money the other way");
    }
    if line.amount != target.amount {
        return Some("that row is for a different amount");
    }
    None
}

/// One lesson per payee, the last choice winning.
///
/// An accept that files the same payee twice, two different ways, means the later answer;
/// learning both would leave the earlier as a rule nobody chose last.
fn distinct_lessons(lessons: impl IntoIterator<Item = Lesson>) -> Vec<Lesson> {
    let mut order: Vec<Lesson> = Vec::new();
    let mut at: HashMap<(MatchedField, String), usize> = HashMap::new();
    for lesson in lessons {
        let key = (lesson.matched_field, lesson.pattern.trim().to_lowercase());
        match at.get(&key) {
            Some(&index) => {
                if let Some(slot) = order.get_mut(index) {
                    *slot = lesson;
                }
            }
            None => {
                at.insert(key, order.len());
                order.push(lesson);
            }
        }
    }
    order
}

/// A line's movement, as far as its bank reference is concerned.
#[derive(Debug, Clone)]
struct Movement {
    account: AccountId,
    reference: Option<String>,
    direction: Direction,
    amount: Money,
    booked_at: OffsetDateTime,
    /// "line 12 of march.ofx (SHOPRITE OSU)", for a message the person can act on.
    described: String,
}

impl Movement {
    fn of(line: &Accepting) -> Self {
        Self {
            account: line.ledger.account_id,
            reference: line.ledger.external_id.clone(),
            direction: line.ledger.direction,
            amount: line.ledger.amount,
            booked_at: line.ledger.booked_at,
            described: format!("{} ({})", describe(&line.row), line.row.candidate.label),
        }
    }

    /// The same payment as `other`: same way, same amount, close enough in time to be one
    /// event. A standing order that carries its mandate as the reference every month is
    /// twelve payments, not one.
    fn same_as(
        &self,
        direction: Direction,
        amount: Money,
        booked_at: OffsetDateTime,
        window: Duration,
    ) -> bool {
        self.direction == direction
            && self.amount == amount
            && (self.booked_at - booked_at).abs() <= window
    }
}

/// A live ledger row already known by a bank reference.
#[derive(Debug, Clone)]
struct Known {
    direction: Direction,
    amount: Money,
    booked_at: OffsetDateTime,
    /// What the row is called, so a refusal can say which one it matched.
    label: String,
    /// Whether the row carries the reference itself. A row accepted from a line whose
    /// reference had to be dropped is still known by it, through the line it came from.
    holds_reference: bool,
}

/// What each account already holds under each bank reference.
type Referenced = HashMap<(AccountId, String), Vec<Known>>;

/// The live ledger rows known by a bank reference any of the lines carry, in one query: the
/// rows holding it, and the rows that earlier lines carrying it were accepted as or merged
/// into — a row typed by hand and matched to a statement line is known by that line's
/// reference from then on.
fn references_in_ledger(
    connection: &rusqlite::Connection,
    lines: &[Accepting],
) -> Result<Referenced, StoreError> {
    let pairs: HashSet<(String, String)> = lines
        .iter()
        .filter_map(|line| {
            line.ledger
                .external_id
                .clone()
                .map(|reference| (line.ledger.account_id.to_string(), reference))
        })
        .collect();
    if pairs.is_empty() {
        return Ok(Referenced::new());
    }
    let wanted: Vec<[String; 2]> = pairs
        .into_iter()
        .map(|(account, reference)| [account, reference])
        .collect();
    let wanted = serde_json::to_string(&wanted).map_err(|error| invalid(error.to_string()))?;
    // Two branches rather than one join with an OR, so each can use its own index. A row
    // accepted with its reference comes back from both; every reader asks `any`, so the
    // repeat is harmless.
    let mut statement = connection
        .prepare(
            "WITH wanted (account_id, external_id) AS (
                 SELECT json_extract(value, '$[0]'), json_extract(value, '$[1]')
                 FROM json_each(?1)
             )
             SELECT t.id AS id, w.account_id AS account_id, w.external_id AS external_id,
                    t.direction AS direction, t.amount_minor AS amount_minor,
                    t.currency AS currency, t.booked_at AS booked_at, t.label AS label,
                    1 AS holds_reference
               FROM wanted w
               JOIN transactions t
                 ON t.account_id = w.account_id AND t.external_id = w.external_id
                AND t.deleted_at IS NULL
             UNION ALL
             SELECT t.id, w.account_id, w.external_id, t.direction, t.amount_minor,
                    t.currency, t.booked_at, t.label, t.external_id IS w.external_id
               FROM wanted w
               JOIN inbox_items i
                 ON i.account_id = w.account_id AND i.external_id = w.external_id
                AND i.status IN ('accepted', 'merged')
               JOIN transactions t
                 ON t.account_id = w.account_id AND t.deleted_at IS NULL
                AND t.id = CASE i.status WHEN 'accepted' THEN i.transaction_id
                                         ELSE i.duplicate_of END",
        )
        .map_err(|error| StoreError::database("prepare the bank reference lookup", &error))?;
    let rows = statement
        .query_map([wanted], |row| Ok(read_known(row)))
        .map_err(|error| StoreError::database("look up bank references", &error))?;
    let mut known = Referenced::new();
    for row in rows {
        let (key, found) =
            row.map_err(|error| StoreError::database("read a bank reference", &error))??;
        known.entry(key).or_default().push(found);
    }
    Ok(known)
}

fn read_known(row: &rusqlite::Row<'_>) -> Result<((AccountId, String), Known), StoreError> {
    let reader = Reader::new("transaction", row)?;
    let currency = reader.currency("currency")?;
    Ok((
        (reader.id("account_id")?, reader.text("external_id")?),
        Known {
            direction: reader.variant("direction")?,
            amount: reader.money("amount_minor", currency)?,
            booked_at: reader.instant("booked_at")?,
            label: reader.text("label")?,
            holds_reference: reader.flag("holds_reference")?,
        },
    ))
}

/// Which lines keep their bank reference, decided before anything is written.
///
/// An account holds a reference once. A line that is the same payment as one the ledger
/// already knows by its reference — same way, same amount, within `window` — is that row
/// arriving again, and is refused with a pointer to marking it as the same payment. So is a
/// second copy of a line earlier in the same accept. Any other line sharing a reference is
/// a movement of its own: banks reuse one reference for a transfer and the charge on it,
/// and standing orders reuse one every month. Such a line is kept as a row, and keeps the
/// reference only if nothing holds it yet; otherwise the row goes in without it.
///
/// Dropping the reference is deliberate: the unique index allows one row per reference. The
/// line's fingerprint still keeps it out of a later import, and the line itself keeps the
/// reference, which is how a later copy of the same charge is still recognised here.
fn references_kept(
    lines: &[Movement],
    known: &Referenced,
    window: Duration,
) -> Result<Vec<bool>, StoreError> {
    let mut earlier: HashMap<(AccountId, &str), Vec<&Movement>> = HashMap::new();
    let mut kept = Vec::with_capacity(lines.len());
    for line in lines {
        let Some(reference) = line.reference.as_deref() else {
            kept.push(false);
            continue;
        };
        let seen = earlier.entry((line.account, reference)).or_default();
        if let Some(first) = seen
            .iter()
            .find(|other| line.same_as(other.direction, other.amount, other.booked_at, window))
        {
            return Err(invalid(format!(
                "{} and {} have the same bank reference and amount, so they are one payment; \
                 add one, and mark the other as the same payment or reject it",
                first.described, line.described
            )));
        }
        let held = known
            .get(&(line.account, reference.to_owned()))
            .map(Vec::as_slice)
            .unwrap_or_default();
        if let Some(row) = held
            .iter()
            .find(|row| line.same_as(row.direction, row.amount, row.booked_at, window))
        {
            return Err(invalid(format!(
                "{} has the same bank reference and amount as \u{201c}{}\u{201d} on {}, \
                 already in this account. Mark it as the same payment, or reject the line",
                line.described,
                row.label,
                row.booked_at.date()
            )));
        }
        kept.push(seen.is_empty() && !held.iter().any(|row| row.holds_reference));
        seen.push(line);
    }
    Ok(kept)
}

fn not_found(line: InboxItemId) -> StoreError {
    StoreError::NotFound {
        entity: ENTITY,
        id: line.to_string(),
    }
}

/// A line as stored.
#[derive(Debug, Clone)]
struct Row {
    id: InboxItemId,
    source: InboxSource,
    origin_ref: Option<String>,
    import_id: Option<Uuid>,
    line_no: Option<u32>,
    candidate: Candidate,
    status: InboxStatus,
}

/// The oldest waiting lines, up to [`INBOX_PAGE`].
fn waiting(connection: &rusqlite::Connection) -> Result<Vec<Row>, StoreError> {
    let page = i64::try_from(INBOX_PAGE).unwrap_or(i64::MAX);
    let mut statement = connection
        .prepare(&format!(
            "SELECT {COLUMNS} FROM inbox_items
             WHERE status = 'pending' AND deleted_at IS NULL
             ORDER BY booked_at, line_no, id
             LIMIT ?1"
        ))
        .map_err(|error| StoreError::database("prepare the inbox", &error))?;
    let rows = statement
        .query_map([page], |row| Ok(read(row)))
        .map_err(|error| StoreError::database("list the inbox", &error))?;
    let mut waiting = Vec::new();
    for row in rows {
        waiting.push(row.map_err(|error| StoreError::database("read an inbox line", &error))??);
    }
    Ok(waiting)
}

fn count_waiting(connection: &rusqlite::Connection) -> Result<usize, StoreError> {
    let total: i64 = connection
        .query_row(
            "SELECT count(*) FROM inbox_items WHERE status = 'pending' AND deleted_at IS NULL",
            [],
            |row| row.get(0),
        )
        .map_err(|error| StoreError::database("count the inbox", &error))?;
    usize::try_from(total).map_err(|error| StoreError::column(ENTITY, "all", "count", error))
}

/// The ledger rows each import's lines have already been merged into, for leaving them out
/// of that import's other lines' suspects.
fn claimed(
    connection: &rusqlite::Connection,
    imports: &[Uuid],
) -> Result<HashSet<(Uuid, TxId)>, StoreError> {
    if imports.is_empty() {
        return Ok(HashSet::new());
    }
    let wanted: HashSet<String> = imports.iter().map(Uuid::to_string).collect();
    let wanted = serde_json::to_string(&wanted).map_err(|error| StoreError::Invalid {
        entity: ENTITY,
        reason: error.to_string(),
    })?;
    let mut statement = connection
        .prepare(
            "SELECT import_id, duplicate_of FROM inbox_items
             WHERE status = 'merged' AND import_id IN (SELECT value FROM json_each(?1))",
        )
        .map_err(|error| StoreError::database("prepare the merged lines", &error))?;
    let rows = statement
        .query_map([wanted], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| StoreError::database("list the merged lines", &error))?;
    let mut claimed = HashSet::new();
    for row in rows {
        let (import, into) =
            row.map_err(|error| StoreError::database("read a merged line", &error))?;
        let import = Uuid::parse_str(&import)
            .map_err(|error| StoreError::column(ENTITY, &import, "import_id", error))?;
        let into = Uuid::parse_str(&into)
            .map(TxId::from)
            .map_err(|error| StoreError::column(ENTITY, &into, "duplicate_of", error))?;
        claimed.insert((import, into));
    }
    Ok(claimed)
}

/// Whether a ledger row was accepted from this import.
///
/// A line is never offered as a duplicate of another line of the statement it came in: the
/// fingerprint has already told them apart, and two identical fares on one statement are
/// two fares.
fn came_from(transaction: &Transaction, import_id: Uuid) -> bool {
    transaction
        .source_ref
        .as_deref()
        .and_then(|reference| reference.strip_prefix(IMPORT_REF_PREFIX))
        .and_then(|rest| rest.split_once(':'))
        .is_some_and(|(id, _)| id == import_id.to_string())
}

/// The span of ledger dates a set of lines could duplicate, if there are any lines.
fn window(rows: &[Row], rules: &MatchRules) -> Option<(OffsetDateTime, OffsetDateTime)> {
    let earliest = rows.iter().map(|row| row.candidate.booked_at).min()?;
    let latest = rows.iter().map(|row| row.candidate.booked_at).max()?;
    Some((earliest - rules.window, latest + rules.window))
}

/// A waiting line dressed as a ledger row, so the duplicate matcher can compare two waiting
/// lines the way it compares a line with the ledger. Never written anywhere; its id is the
/// line's own.
fn stand_in(row: &Row) -> Transaction {
    let line = &row.candidate;
    Transaction {
        id: TxId::from(*row.id.as_uuid()),
        account_id: line
            .account_id
            .unwrap_or_else(|| AccountId::from(Uuid::nil())),
        direction: line.direction,
        amount: line.amount,
        booked_at: line.booked_at,
        category_id: None,
        label: line.label.clone(),
        counterparty: line.counterparty.clone(),
        note: None,
        status: TxStatus::Pending,
        source: TxSource::Csv,
        source_ref: None,
        // Left off on purpose. Every line is in the index it is looked up in, and a
        // reference match is decisive and returned alone — so a line carrying one would find
        // only itself and hide the copy from the other import behind it.
        external_id: None,
        recurring_id: None,
        transfer_id: None,
        counted: None,
        sync: SyncMeta {
            created_at: line.booked_at,
            updated_at: line.booked_at,
            deleted_at: None,
            device_id: DeviceId::from(Uuid::nil()),
        },
    }
}

/// Reads one line.
fn read(row: &rusqlite::Row<'_>) -> Result<Row, StoreError> {
    let reader = Reader::new(ENTITY, row)?;
    let currency = reader.currency("currency")?;
    let balance: Option<i64> = reader.optional_narrowed("reported_balance_minor")?;
    let import_id: Option<Uuid> = reader.optional_id("import_id")?;
    Ok(Row {
        id: reader.id("id")?,
        source: reader.variant("source")?,
        origin_ref: reader.optional_text("origin_ref")?,
        import_id,
        line_no: reader.optional_narrowed("line_no")?,
        candidate: Candidate {
            account_id: reader.optional_id("account_id")?,
            direction: reader.variant("direction")?,
            amount: reader.money("amount_minor", currency)?,
            booked_at: reader.instant("booked_at")?,
            label: reader.text("label")?,
            counterparty: reader.optional_text("counterparty")?,
            category_id: reader.optional_id("category_id")?,
            category_confidence_bps: reader.narrowed("category_confidence_bps")?,
            external_id: reader.optional_text("external_id")?,
            reported_balance: balance.map(|minor| Money::new(minor, currency)),
        },
        status: reader.variant("status")?,
    })
}

/// What every line of one import shares.
struct Arrival<'a> {
    import_id: Uuid,
    source: InboxSource,
    file_name: Option<&'a str>,
    now: OffsetDateTime,
    device: String,
}

/// Writes one staged line, or nothing if a line with its fingerprint is already in the
/// inbox. Returns how many rows it wrote.
fn stage_line(
    connection: &rusqlite::Connection,
    arrival: &Arrival<'_>,
    line: &Staged,
) -> Result<usize, StoreError> {
    let candidate = &line.candidate;
    let stamped = sql::millis_from_instant(ENTITY, arrival.now)?;
    let booked_at = sql::millis_from_instant(
        ENTITY,
        sql::to_stored_precision(ENTITY, candidate.booked_at)?,
    )?;
    connection
        .execute(
            "INSERT INTO inbox_items (
                 id, source, received_at, origin_ref, fingerprint, account_id, direction,
                 amount_minor, currency, booked_at, label, counterparty, category_id,
                 category_confidence_bps, external_id, reported_balance_minor,
                 created_at, updated_at, device_id, import_id, line_no
             ) VALUES (
                 ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                 ?3, ?3, ?17, ?18, ?19
             )
             ON CONFLICT (fingerprint) DO NOTHING",
            rusqlite::params![
                Uuid::now_v7().to_string(),
                arrival.source.as_str(),
                stamped,
                arrival.file_name,
                line.fingerprint,
                candidate.account_id.map(|id| id.to_string()),
                candidate.direction.as_str(),
                candidate.amount.minor(),
                candidate.amount.currency().code(),
                booked_at,
                candidate.label,
                candidate.counterparty,
                candidate.category_id.map(|id| id.to_string()),
                candidate.category_confidence_bps,
                candidate.external_id,
                candidate.reported_balance.map(Money::minor),
                arrival.device,
                arrival.import_id.to_string(),
                line.line_no,
            ],
        )
        .map_err(|error| StoreError::database("stage a statement line", &error))
}

/// The last path segment of a file name, with control characters dropped and cut to length;
/// `None` if nothing is left. Platforms hand over a bare name, but a path in one says
/// something about the person's storage that the inbox has no use for.
fn tidy_file_name(raw: &str) -> Option<String> {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let tidy: String = base
        .chars()
        .filter(|c| !c.is_control())
        .take(MOST_FILE_NAME_CHARS)
        .collect();
    let tidy = tidy.trim();
    (!tidy.is_empty()).then(|| tidy.to_owned())
}

fn invalid(reason: String) -> StoreError {
    StoreError::Invalid {
        entity: ENTITY,
        reason,
    }
}

#[cfg(test)]
mod tests {
    use mt_core::money::Currency;
    use time::macros::datetime;

    use super::*;

    const NOV_3: OffsetDateTime = datetime!(2026-11-03 09:00 UTC);
    const WINDOW: Duration = Duration::days(2);

    fn account() -> AccountId {
        AccountId::from(Uuid::from_u128(1))
    }

    fn ghs(minor: i64) -> Money {
        Money::new(minor, Currency::parse("GHS").unwrap())
    }

    fn line(no: u32, reference: Option<&str>, minor: i64, at: OffsetDateTime) -> Movement {
        Movement {
            account: account(),
            reference: reference.map(str::to_owned),
            direction: Direction::Out,
            amount: ghs(minor),
            booked_at: at,
            described: format!("line {no}"),
        }
    }

    fn held(minor: i64, at: OffsetDateTime, holds_reference: bool) -> Known {
        Known {
            label: "Transfer".to_owned(),
            direction: Direction::Out,
            amount: ghs(minor),
            booked_at: at,
            holds_reference,
        }
    }

    fn ledger(reference: &str, rows: Vec<Known>) -> Referenced {
        HashMap::from([((account(), reference.to_owned()), rows)])
    }

    fn refused(result: Result<Vec<bool>, StoreError>) -> String {
        match result {
            Err(StoreError::Invalid { reason, .. }) => reason,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn a_new_reference_is_kept_and_a_line_without_one_has_none_to_keep() {
        let lines = [line(1, Some("R"), 500, NOV_3), line(2, None, 100, NOV_3)];
        assert_eq!(
            references_kept(&lines, &Referenced::new(), WINDOW).unwrap(),
            [true, false]
        );
    }

    #[test]
    fn a_charge_beside_its_transfer_is_kept_without_the_reference() {
        let lines = [line(1, Some("R"), 100, NOV_3)];
        let known = ledger("R", vec![held(50_000, NOV_3, true)]);
        assert_eq!(references_kept(&lines, &known, WINDOW).unwrap(), [false]);
    }

    #[test]
    fn the_same_payment_already_in_the_ledger_is_refused() {
        let lines = [line(7, Some("R"), 50_000, NOV_3)];
        let known = ledger("R", vec![held(50_000, NOV_3, true)]);
        assert!(refused(references_kept(&lines, &known, WINDOW)).contains("line 7"));
    }

    #[test]
    fn a_second_copy_of_a_charge_is_refused_in_one_accept() {
        // The transfer is in the ledger; two copies of its charge arrive together.
        let lines = [
            line(1, Some("R"), 100, NOV_3),
            line(2, Some("R"), 100, NOV_3),
        ];
        let known = ledger("R", vec![held(50_000, NOV_3, true)]);
        let reason = refused(references_kept(&lines, &known, WINDOW));
        assert!(reason.contains("line 1 and line 2"), "{reason}");

        let empty = [
            line(1, Some("R"), 50_000, NOV_3),
            line(2, Some("R"), 100, NOV_3),
            line(3, Some("R"), 100, NOV_3),
        ];
        let reason = refused(references_kept(&empty, &Referenced::new(), WINDOW));
        assert!(reason.contains("line 2 and line 3"), "{reason}");
    }

    #[test]
    fn a_charge_accepted_earlier_without_its_reference_is_still_known_by_it() {
        let lines = [line(4, Some("R"), 100, NOV_3)];
        let known = ledger(
            "R",
            vec![held(50_000, NOV_3, true), held(100, NOV_3, false)],
        );
        assert!(refused(references_kept(&lines, &known, WINDOW)).contains("line 4"));
    }

    #[test]
    fn the_first_of_two_movements_keeps_the_reference() {
        let lines = [
            line(1, Some("R"), 100, NOV_3),
            line(2, Some("R"), 50_000, NOV_3),
        ];
        assert_eq!(
            references_kept(&lines, &Referenced::new(), WINDOW).unwrap(),
            [true, false]
        );
    }

    #[test]
    fn a_standing_order_reusing_its_reference_each_month_is_a_new_payment() {
        let december = datetime!(2026-12-03 09:00 UTC);
        let known = ledger("MANDATE", vec![held(20_000, NOV_3, true)]);
        assert_eq!(
            references_kept(
                &[line(1, Some("MANDATE"), 20_000, december)],
                &known,
                WINDOW
            )
            .unwrap(),
            [false]
        );
        let both = [
            line(1, Some("MANDATE"), 20_000, NOV_3),
            line(2, Some("MANDATE"), 20_000, december),
        ];
        assert_eq!(
            references_kept(&both, &Referenced::new(), WINDOW).unwrap(),
            [true, false]
        );
    }

    #[test]
    fn the_window_is_inclusive_and_a_second_past_it_is_a_new_payment() {
        let known = ledger("R", vec![held(100, NOV_3, true)]);
        let at_edge = [line(1, Some("R"), 100, NOV_3 + WINDOW)];
        assert!(refused(references_kept(&at_edge, &known, WINDOW)).contains("line 1"));
        let past = [line(
            1,
            Some("R"),
            100,
            NOV_3 + WINDOW + Duration::seconds(1),
        )];
        assert_eq!(references_kept(&past, &known, WINDOW).unwrap(), [false]);
    }

    #[test]
    fn a_refund_under_the_same_reference_is_its_own_movement() {
        let known = ledger("R", vec![held(100, NOV_3, true)]);
        let refund = [Movement {
            direction: Direction::In,
            ..line(1, Some("R"), 100, NOV_3)
        }];
        assert_eq!(references_kept(&refund, &known, WINDOW).unwrap(), [false]);
    }

    #[test]
    fn the_same_reference_in_another_account_is_unrelated() {
        let known = ledger("R", vec![held(100, NOV_3, true)]);
        let elsewhere = [Movement {
            account: AccountId::from(Uuid::from_u128(2)),
            ..line(1, Some("R"), 100, NOV_3)
        }];
        assert_eq!(references_kept(&elsewhere, &known, WINDOW).unwrap(), [true]);
    }

    #[test]
    fn a_payee_filed_twice_is_learned_once_the_last_way() {
        let first = CategoryId::from(Uuid::from_u128(10));
        let last = CategoryId::from(Uuid::from_u128(11));
        let lesson = |pattern: &str, category_id| Lesson {
            matched_field: MatchedField::Counterparty,
            pattern: pattern.to_owned(),
            category_id,
        };
        let learned = distinct_lessons([lesson("Shoprite", first), lesson(" SHOPRITE ", last)]);
        assert_eq!(learned.len(), 1);
        assert_eq!(learned[0].category_id, last);
    }

    #[test]
    fn an_accepted_row_says_it_came_the_way_its_line_did() {
        assert_eq!(tx_source(InboxSource::Csv), TxSource::Csv);
        assert_eq!(tx_source(InboxSource::Ofx), TxSource::Ofx);
        assert_eq!(tx_source(InboxSource::Sms), TxSource::Sms);
        assert_eq!(tx_source(InboxSource::Receipt), TxSource::Receipt);
    }

    #[test]
    fn a_file_name_keeps_only_its_last_segment() {
        assert_eq!(
            tidy_file_name("statement.csv").as_deref(),
            Some("statement.csv")
        );
        assert_eq!(
            tidy_file_name("C:\\Users\\me\\nov.csv").as_deref(),
            Some("nov.csv")
        );
        assert_eq!(
            tidy_file_name("/home/me/nov.ofx").as_deref(),
            Some("nov.ofx")
        );
        assert_eq!(tidy_file_name("nov\u{7}.csv").as_deref(), Some("nov.csv"));
        assert_eq!(tidy_file_name("  \t"), None);
        assert_eq!(tidy_file_name("dir/"), None);
    }

    #[test]
    fn a_long_file_name_is_cut_to_length_by_characters_not_bytes() {
        let long = "é".repeat(300);
        let tidy = tidy_file_name(&long).unwrap();
        assert_eq!(tidy.chars().count(), 200);
    }
}
