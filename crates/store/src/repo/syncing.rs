//! Rows in and out for the sync: what this device has not sent yet, marking it sent, and
//! applying what another device sent.
//!
//! Which copy of a row wins is `mt_sync::version::decide`; this module only reads the local
//! side of that question and writes the answer. A row written from another device is
//! written whole, with that device's stamp and device id, and is not marked unsent: it came
//! from elsewhere and is not this device's to pass on.

use std::collections::{HashMap, HashSet};

use mt_core::ids::DeviceId;
use mt_core::model::{Account, Budget, Category, CategoryRule, RecurringRule, Transaction};
use mt_sync::row::Row;
use mt_sync::transport::Refusal;
use mt_sync::version::{Decision, Local, Version, decide};
use rusqlite::{Connection, OptionalExtension};
use uuid::Uuid;

use crate::change::Table;
use crate::error::StoreError;
use crate::open::Store;
use crate::repo::{accounts, budgets, categories, recurring, suggest, transactions};
use crate::sql::{self, Reader};

/// For error messages about the sync columns themselves.
const ENTITY: &str = "synced row";

/// The kind of schema rule a foreign key is, as [`refused_by_schema`] names it.
const REFERENCE: &str = "reference";

/// What applying a batch of rows from another device did, counted in copies: a batch that
/// carries two copies of one row counts each, so the four counts add up to the batch's
/// length.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// Copies of rows this device did not have, now written.
    pub inserted: usize,
    /// Copies newer than what this device had, written over it.
    pub replaced: usize,
    /// Copies older than what this device has, left out.
    pub kept: usize,
    /// Copies of exactly the write this device already has.
    pub same: usize,
    /// Rows where a change made on this device, not yet sent, lost to a newer one from
    /// elsewhere. Only reported: whether to show it is still open (`docs/PLAN.md`).
    pub overwritten: Vec<Overwritten>,
}

/// A row whose unsent local change was replaced by a newer one from another device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overwritten {
    /// The table it is in.
    pub table: Table,
    /// Its id.
    pub id: Uuid,
}

/// The tables the sync carries, parents before the rows that point at them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Synced {
    Accounts,
    Categories,
    Recurring,
    Transactions,
    CategoryRules,
    Budgets,
}

impl Synced {
    /// Every synced table, in an order where a row's references come before it: a series
    /// points at an account and a category, a row at its series, a rule and a budget at
    /// their category.
    const IN_ORDER: [Self; 6] = [
        Self::Accounts,
        Self::Categories,
        Self::Recurring,
        Self::Transactions,
        Self::CategoryRules,
        Self::Budgets,
    ];

    const fn of(row: &Row) -> Self {
        match row {
            Row::Account(_) => Self::Accounts,
            Row::Category(_) => Self::Categories,
            Row::Recurring(_) => Self::Recurring,
            Row::Transaction(_) => Self::Transactions,
            Row::CategoryRule(_) => Self::CategoryRules,
            Row::Budget(_) => Self::Budgets,
        }
    }

    /// The table's name in SQL. A fixed spelling, never from input.
    const fn name(self) -> &'static str {
        match self {
            Self::Accounts => "accounts",
            Self::Categories => "categories",
            Self::Recurring => "recurring",
            Self::Transactions => "transactions",
            Self::CategoryRules => "category_rules",
            Self::Budgets => "budgets",
        }
    }

    /// The table, for the change bus and for callers.
    const fn table(self) -> Table {
        match self {
            Self::Accounts => Table::Accounts,
            Self::Categories => Table::Categories,
            Self::Recurring => Table::Recurring,
            Self::Transactions => Table::Transactions,
            Self::CategoryRules => Table::CategoryRules,
            Self::Budgets => Table::Budgets,
        }
    }

    /// What one row is called in error messages.
    const fn entity(self) -> &'static str {
        match self {
            Self::Accounts => "account",
            Self::Categories => "category",
            Self::Recurring => "series",
            Self::Transactions => "transaction",
            Self::CategoryRules => "category rule",
            Self::Budgets => "budget",
        }
    }

    /// The synced tables whose rows point at rows of this one.
    const fn pointed_at_by(self) -> &'static [Self] {
        match self {
            Self::Accounts => &[Self::Recurring, Self::Transactions],
            Self::Categories => &[
                Self::Categories,
                Self::Recurring,
                Self::Transactions,
                Self::CategoryRules,
                Self::Budgets,
            ],
            Self::Recurring => &[Self::Transactions],
            Self::Transactions | Self::CategoryRules | Self::Budgets => &[],
        }
    }

    /// What a row of the table named `name` is called, for a table the sync carries.
    fn entity_of(name: &str) -> Option<&'static str> {
        Self::IN_ORDER
            .into_iter()
            .find(|synced| synced.name() == name)
            .map(Self::entity)
    }

    /// The order unsent rows are read in. A category's parent goes before it, so a batch
    /// cut short never sends a subcategory ahead of the category it sits in.
    const fn sending_order(self) -> &'static str {
        match self {
            Self::Categories => "parent_id IS NOT NULL, created_at, id",
            _ => "created_at, id",
        }
    }

    /// Reads one stored row of this table as a row to send.
    fn read(self, row: &rusqlite::Row<'_>) -> Result<Row, StoreError> {
        Ok(match self {
            Self::Accounts => Row::Account(accounts::read(row)?),
            Self::Categories => Row::Category(categories::read(row)?),
            Self::Recurring => Row::Recurring(RecurringRule {
                // This device's progress through the series, not part of the row.
                generated_through: None,
                ..recurring::read(row)?
            }),
            Self::Transactions => Row::Transaction(transactions::read(row)?),
            Self::CategoryRules => Row::CategoryRule(suggest::read_rule(row)?),
            Self::Budgets => Row::Budget(budgets::read(row)?),
        })
    }
}

impl Store {
    /// Up to `most` rows changed on this device and not yet sent, parents first: every
    /// account before any category, every category before any series, and so on. Deleted
    /// rows are included, since a deletion is a change the other devices need.
    ///
    /// The batch stays unsent until [`Store::mark_sent`] is called with it, so a send that
    /// fails is simply read again next time.
    ///
    /// # Errors
    /// [`StoreError::Database`] if a query fails, or [`StoreError::UnreadableRow`].
    pub fn unsent(&self, most: usize) -> Result<Vec<Row>, StoreError> {
        let connection = self.connection()?;
        let mut rows = Vec::new();
        for synced in Synced::IN_ORDER {
            let room = most.saturating_sub(rows.len());
            if room == 0 {
                break;
            }
            rows.extend(unsent_in(&connection, synced, room)?);
        }
        Ok(rows)
    }

    /// Marks rows as sent, returning how many were.
    ///
    /// A row is marked only if it is still at the write that was sent. One edited again
    /// since it was read out stays unsent, so that edit goes out next time rather than
    /// being lost behind the copy already sent.
    ///
    /// # Errors
    /// [`StoreError::Invalid`] for a stamp too far from 1970 to count in milliseconds, or
    /// [`StoreError::Database`].
    pub fn mark_sent(&self, sent: &[Row]) -> Result<usize, StoreError> {
        let mut by_table: HashMap<Synced, Vec<serde_json::Value>> = HashMap::new();
        for row in sent {
            let version = row.version();
            by_table
                .entry(Synced::of(row))
                .or_default()
                .push(serde_json::json!([
                    row.id().to_string(),
                    sql::millis_from_instant(ENTITY, version.updated_at())?,
                    version.device_id().to_string(),
                ]));
        }
        if by_table.is_empty() {
            return Ok(0);
        }
        let mut connection = self.connection()?;
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin marking rows sent", &error))?;
        let mut marked = 0;
        for synced in Synced::IN_ORDER {
            let Some(versions) = by_table.remove(&synced) else {
                continue;
            };
            // One statement per table, the sent versions passed as one JSON parameter.
            marked += transaction
                .execute(
                    &format!(
                        "UPDATE {} SET dirty = 0
                         WHERE dirty = 1 AND (id, updated_at, device_id) IN (
                             SELECT value ->> 0, value ->> 1, value ->> 2 FROM json_each(?1))",
                        synced.name()
                    ),
                    [serde_json::Value::Array(versions).to_string()],
                )
                .map_err(|error| {
                    StoreError::database(format!("mark {} rows sent", synced.name()), &error)
                })?;
        }
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit marking rows sent", &error))?;
        Ok(marked)
    }

    /// Marks unsent again every row whose last write was this device's, deleted ones
    /// included, and returns how many were marked. Nothing else about a row changes: it goes
    /// out as the same write it was, so a device that already has it sees the same copy.
    ///
    /// The sync calls this when this device's slot in a shared ledger was emptied or put
    /// back to an older copy, so that everything this device wrote is in the folder again.
    ///
    /// # Errors
    /// [`StoreError::Database`]; nothing is marked when it fails.
    pub fn resend_own(&self) -> Result<usize, StoreError> {
        let device = self.device_id().to_string();
        let mut connection = self.connection()?;
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin marking own rows to resend", &error))?;
        let mut marked = 0;
        for synced in Synced::IN_ORDER {
            marked += transaction
                .execute(
                    &format!(
                        "UPDATE {} SET dirty = 1 WHERE dirty = 0 AND device_id = ?1",
                        synced.name()
                    ),
                    [&device],
                )
                .map_err(|error| {
                    StoreError::database(
                        format!("mark own {} rows to resend", synced.name()),
                        &error,
                    )
                })?;
        }
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit marking own rows to resend", &error))?;
        Ok(marked)
    }

    /// Applies rows sent by another device, all or none.
    ///
    /// Each row is settled against this device's copy by [`decide`]: written if it is new
    /// here or newer than the copy here, left alone otherwise. Rows within the batch may
    /// come in any order; references between them are checked once the whole batch is
    /// written. A row that appears twice is settled twice, so the newer copy wins whichever
    /// comes first.
    ///
    /// A series keeps this device's own progress through it (`generated_through`): a new
    /// series starts with none, and a replaced one keeps what it had.
    ///
    /// A budget is checked against the live budgets once the batch is written, as setting
    /// one here is: two devices that each set a limit on the same spending over overlapping
    /// dates are refused, naming both, until budgets get a merge rule of their own.
    ///
    /// # Errors
    /// Nothing is written on any of these:
    /// - [`StoreError::Invalid`] for a row the model refuses, or one the schema refuses;
    /// - [`StoreError::Waiting`] for a row pointing at one this device does not have and
    ///   the batch does not bring, which another device's changes may still bring;
    /// - [`StoreError::Conflict`] for rows two devices made that cannot both stand: a
    ///   budget overlapping another, a second row for one bank reference or planned date,
    ///   or a reference to an account in another currency;
    /// - [`StoreError::Database`] for any other failure.
    ///
    /// A failure telling the screens, after the commit, leaves the rows written.
    pub fn apply_incoming(&self, rows: &[Row]) -> Result<Applied, StoreError> {
        for row in rows {
            row.validate().map_err(|reason| StoreError::Invalid {
                entity: Synced::of(row).entity(),
                reason: format!("{} from another device: {reason}", row.id()),
            })?;
        }
        if rows.is_empty() {
            return Ok(Applied::default());
        }

        let mut connection = self.connection()?;
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin applying rows", &error))?;
        // Checked at commit instead of per statement, so a batch may carry a row before the
        // row it points at. Reset by SQLite when the transaction ends.
        transaction
            .execute_batch("PRAGMA defer_foreign_keys = ON;")
            .map_err(|error| StoreError::database("defer reference checks", &error))?;

        let mut held = local_versions(&transaction, rows)?;
        let mut applied = Applied::default();
        let mut written: HashSet<Synced> = HashSet::new();
        let mut arrived_ids: HashSet<Uuid> = HashSet::new();
        // Checked against the others once all are in, as they then stand.
        let mut budgets_written: HashSet<Uuid> = HashSet::new();
        for row in rows {
            let synced = Synced::of(row);
            let key = (synced, row.id());
            let arrived = row.version();
            match decide(held.get(&key).copied(), arrived) {
                Decision::Insert => applied.inserted += 1,
                Decision::Replace { overwrites_unsent } => {
                    applied.replaced += 1;
                    if overwrites_unsent {
                        applied.overwritten.push(Overwritten {
                            table: synced.table(),
                            id: row.id(),
                        });
                    }
                }
                Decision::Keep => {
                    applied.kept += 1;
                    continue;
                }
                Decision::Same => {
                    applied.same += 1;
                    continue;
                }
            }
            write(&transaction, row)?;
            written.insert(synced);
            arrived_ids.insert(row.id());
            if synced == Synced::Budgets {
                budgets_written.insert(row.id());
            }
            held.insert(
                key,
                Local {
                    version: arrived,
                    is_unsent: false,
                },
            );
        }

        refuse_dangling(&transaction, &written, &arrived_ids)?;
        refuse_overlapping_budgets(&transaction, &budgets_written)?;
        transaction
            .commit()
            .map_err(|error| match refused_by_schema(&error) {
                // References between synced tables were checked above, so one that fails
                // here is from a table kept only on this device — the inbox, a mapping —
                // pointing at a row the batch changes. The sender did nothing wrong. No path
                // reaches it today — a synced row keeps its id and is never removed, only
                // marked deleted — so this guards a later schema, not a known case.
                Some(REFERENCE) => StoreError::Conflict {
                    entity: "row from another device",
                    reason: format!(
                        "a row kept only on this device points at one the batch changes ({error})"
                    ),
                },
                Some(constraint) => StoreError::Invalid {
                    entity: "row from another device",
                    reason: format!("the batch breaks a {constraint} rule of the schema ({error})"),
                },
                None => StoreError::database("commit rows from another device", &error),
            })?;
        drop(connection);
        let tables: Vec<Table> = Synced::IN_ORDER
            .into_iter()
            .filter(|synced| written.contains(synced))
            .map(Synced::table)
            .collect();
        if !tables.is_empty() {
            self.published(&tables)?;
        }
        Ok(applied)
    }
}

/// The store as the sync's transport sees it (`mt_sync::transport`): the three calls above,
/// with a refusal sorted by whether another device's log may still settle it.
impl mt_sync::transport::Ledger for Store {
    type Applied = Applied;
    type Error = StoreError;

    fn device_id(&self) -> DeviceId {
        Self::device_id(self)
    }

    fn unsent(&self, most: usize) -> Result<Vec<Row>, StoreError> {
        Self::unsent(self, most)
    }

    fn mark_sent(&self, rows: &[Row]) -> Result<usize, StoreError> {
        Self::mark_sent(self, rows)
    }

    fn resend_own(&self) -> Result<usize, StoreError> {
        Self::resend_own(self)
    }

    fn changed(applied: &Applied) -> bool {
        applied.inserted > 0 || applied.replaced > 0 || !applied.overwritten.is_empty()
    }

    fn apply_incoming(&self, rows: &[Row]) -> Result<Applied, Refusal<StoreError>> {
        Self::apply_incoming(self, rows).map_err(|error| match error {
            StoreError::Waiting { .. } => Refusal::Waiting(error),
            StoreError::Conflict { .. } => Refusal::Conflict(error),
            StoreError::Invalid { .. } => Refusal::Rejected(error),
            _ => Refusal::Failed(error),
        })
    }
}

/// Makes every unsent row another device wrote this device's own write, stamped a
/// millisecond after its last write. Returns how many.
///
/// A restore calls this inside its transaction. A backup taken on one phone holds the rows
/// that phone had not sent yet, still under its device id; restored onto another phone they
/// would go out in that phone's log, and every reader refuses a row its log's device did not
/// write, stopping that slot for good. Sending them is now this device's write, so it takes
/// the stamp: the old phone's unsent edits still reach the shared ledger, even if that phone
/// is gone.
///
/// One step past its own write, never the time of the restore: that is enough to win over the
/// old phone's copy of the same write, and any edit really made after it — on another device,
/// while the backup sat in a drawer — still wins. Stamped with the restore's time, a stale
/// backup would undo every later edit to its unsent rows everywhere.
///
/// # Errors
/// [`StoreError::Database`]; the caller's transaction then rolls the restore back.
pub(crate) fn adopt_unsent(connection: &Connection, device: DeviceId) -> Result<usize, StoreError> {
    let device = device.to_string();
    // Rows no device wrote are never unsent; kept out all the same, as `adopt_all` keeps
    // them, so they can never be counted as shared.
    let nobody = mt_core::ids::NO_DEVICE.to_string();
    let mut adopted = 0;
    for synced in Synced::IN_ORDER {
        adopted += connection
            .execute(
                &format!(
                    "UPDATE {} SET updated_at = updated_at + 1, device_id = ?1
                     WHERE dirty = 1 AND device_id IS NOT ?1 AND device_id IS NOT ?2",
                    synced.name()
                ),
                [&device, &nobody],
            )
            .map_err(|error| {
                StoreError::database(format!("adopt unsent {} rows", synced.name()), &error)
            })?;
    }
    Ok(adopted)
}

/// How many rows this device wrote, sent or not, deleted or not: every one
/// [`Store::resend_own`] would send again. A restore resends them all, since it forgets how
/// far this device's own slot was written.
///
/// # Errors
/// [`StoreError::Database`].
pub(crate) fn own_rows(connection: &Connection, device: DeviceId) -> Result<usize, StoreError> {
    let device = device.to_string();
    let mut found = 0;
    for synced in Synced::IN_ORDER {
        let count: i64 = connection
            .query_row(
                &format!(
                    "SELECT count(*) FROM {} WHERE device_id = ?1",
                    synced.name()
                ),
                [&device],
                |row| row.get(0),
            )
            .map_err(|error| {
                StoreError::database(format!("count unsent {} rows", synced.name()), &error)
            })?;
        found += usize::try_from(count).unwrap_or(usize::MAX);
    }
    Ok(found)
}

/// Makes every row another device wrote, sent or not, this device's own write: stamped a
/// millisecond after its last write and marked unsent. Rows no device wrote — starters,
/// untouched planned rows — are left alone, as every device makes them the same way.
/// Returns how many.
///
/// Joining a shared ledger calls this. A ledger can hold rows from another shared ledger it
/// left, or from a backup of another device; in the new ledger only this device can send
/// them, and its own rows that point at them would otherwise wait for them for good.
///
/// # Errors
/// [`StoreError::Database`]; the caller's transaction then rolls the join back.
pub(crate) fn adopt_all(connection: &Connection, device: DeviceId) -> Result<usize, StoreError> {
    let device = device.to_string();
    let nobody = mt_core::ids::NO_DEVICE.to_string();
    let mut adopted = 0;
    for synced in Synced::IN_ORDER {
        adopted += connection
            .execute(
                &format!(
                    "UPDATE {} SET updated_at = updated_at + 1, device_id = ?1, dirty = 1
                     WHERE device_id IS NOT ?1 AND device_id IS NOT ?2",
                    synced.name()
                ),
                [&device, &nobody],
            )
            .map_err(|error| {
                StoreError::database(format!("adopt {} rows", synced.name()), &error)
            })?;
    }
    Ok(adopted)
}

/// Up to `room` unsent rows of one table, in sending order.
fn unsent_in(connection: &Connection, synced: Synced, room: usize) -> Result<Vec<Row>, StoreError> {
    let limit = i64::try_from(room).unwrap_or(i64::MAX);
    let mut statement = connection
        .prepare(&format!(
            "SELECT * FROM {} WHERE dirty = 1 ORDER BY {} LIMIT ?1",
            synced.name(),
            synced.sending_order()
        ))
        .map_err(|error| {
            StoreError::database(format!("prepare unsent {}", synced.name()), &error)
        })?;
    let found = statement
        .query_map([limit], |row| Ok(synced.read(row)))
        .map_err(|error| StoreError::database(format!("list unsent {}", synced.name()), &error))?;
    let mut rows = Vec::new();
    for row in found {
        rows.push(row.map_err(|error| {
            StoreError::database(format!("read unsent {}", synced.name()), &error)
        })??);
    }
    Ok(rows)
}

/// This device's version of every row in `rows` that it holds, deleted ones included.
/// One query per table, the ids passed as one JSON parameter.
fn local_versions(
    connection: &Connection,
    rows: &[Row],
) -> Result<HashMap<(Synced, Uuid), Local>, StoreError> {
    let mut ids: HashMap<Synced, Vec<String>> = HashMap::new();
    for row in rows {
        ids.entry(Synced::of(row))
            .or_default()
            .push(row.id().to_string());
    }
    let mut held = HashMap::new();
    for (synced, wanted) in ids {
        let mut statement = connection
            .prepare(&format!(
                "SELECT id, updated_at, device_id, dirty FROM {}
                 WHERE id IN (SELECT value FROM json_each(?1))",
                synced.name()
            ))
            .map_err(|error| StoreError::database("prepare the local versions", &error))?;
        let found = statement
            .query_map([serde_json::json!(wanted).to_string()], |row| {
                Ok(read_local(synced, row))
            })
            .map_err(|error| StoreError::database("read the local versions", &error))?;
        for local in found {
            let (id, local) =
                local.map_err(|error| StoreError::database("read a local version", &error))??;
            held.insert((synced, id), local);
        }
    }
    Ok(held)
}

/// One row's id and sync state.
fn read_local(synced: Synced, row: &rusqlite::Row<'_>) -> Result<(Uuid, Local), StoreError> {
    let reader = Reader::new(synced.entity(), row)?;
    let device_id: DeviceId = reader.id("device_id")?;
    Ok((
        reader.id("id")?,
        Local {
            version: Version::new(reader.instant("updated_at")?, device_id),
            is_unsent: reader.flag("dirty")?,
        },
    ))
}

/// Refuses a batch that leaves a row pointing at one this device does not have, naming
/// the row, before the commit would refuse it without saying which.
///
/// Checks only the tables written and the tables that point at them: a row elsewhere
/// cannot have lost its reference to this batch.
fn refuse_dangling(
    connection: &Connection,
    written: &HashSet<Synced>,
    arrived: &HashSet<Uuid>,
) -> Result<(), StoreError> {
    let checked: HashSet<Synced> = written
        .iter()
        .flat_map(|synced| core::iter::once(*synced).chain(synced.pointed_at_by().iter().copied()))
        .collect();
    for synced in Synced::IN_ORDER
        .into_iter()
        .filter(|synced| checked.contains(synced))
    {
        let dangling: Option<(i64, String)> = connection
            .query_row(
                &format!("PRAGMA foreign_key_check({})", synced.name()),
                [],
                |row| Ok((row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(|error| StoreError::database("check the batch's references", &error))?;
        let Some((rowid, parent)) = dangling else {
            continue;
        };
        let id: String = connection
            .query_row(
                &format!("SELECT id FROM {} WHERE rowid = ?1", synced.name()),
                [rowid],
                |row| row.get(0),
            )
            .map_err(|error| StoreError::database("name a row with a missing reference", &error))?;
        let is_arrived = Uuid::parse_str(&id).is_ok_and(|id| arrived.contains(&id));
        return Err(refusal_for_dangling(
            connection, synced, rowid, &id, &parent, is_arrived,
        )?);
    }
    Ok(())
}

/// The refusal for one row whose reference is missing: waiting, if another device's
/// changes could still bring what it points at; a conflict, if they cannot.
///
/// A row points at its account by id and currency together, so an account that is here
/// in another currency is a conflict, as is a row already here that a newer account from
/// elsewhere left behind. Only a row that arrived pointing at something not here at all
/// may be waiting.
fn refusal_for_dangling(
    connection: &Connection,
    synced: Synced,
    rowid: i64,
    id: &str,
    parent: &str,
    is_arrived: bool,
) -> Result<StoreError, StoreError> {
    let entity = synced.entity();
    if !is_arrived {
        return Ok(StoreError::Conflict {
            entity,
            reason: format!(
                "{id}, already on this device, points at an account that another device's \
                 copy has put in another currency"
            ),
        });
    }
    if parent == Synced::Accounts.name() && account_is_here(connection, synced, rowid)? {
        return Ok(StoreError::Conflict {
            entity,
            reason: format!(
                "{id} from another device is in another currency than its account here"
            ),
        });
    }
    Ok(StoreError::Waiting {
        entity,
        reason: format!(
            "{id} from another device points at {} this device does not have yet",
            with_article(Synced::entity_of(parent).unwrap_or(parent))
        ),
    })
}

/// "an account", "a category".
fn with_article(noun: &str) -> String {
    let article = if noun.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    };
    format!("{article} {noun}")
}

/// Whether the account a row of `synced` points at is here, in whatever currency.
fn account_is_here(
    connection: &Connection,
    synced: Synced,
    rowid: i64,
) -> Result<bool, StoreError> {
    connection
        .query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM accounts
                                WHERE id = (SELECT account_id FROM {} WHERE rowid = ?1))",
                synced.name()
            ),
            [rowid],
            |row| row.get(0),
        )
        .map_err(|error| StoreError::database("look for a row's account", &error))
}

/// Refuses a budget from another device that overlaps a live one on the same spending,
/// as setting it here would be refused. Read back as stored, so a budget the batch also
/// deleted, or one it carried twice, is judged by where it ended up.
fn refuse_overlapping_budgets(
    connection: &Connection,
    written: &HashSet<Uuid>,
) -> Result<(), StoreError> {
    if written.is_empty() {
        return Ok(());
    }
    let live = budgets::all(connection)?;
    for budget in live
        .iter()
        .filter(|budget| written.contains(budget.id.as_uuid()))
    {
        if let Some(other) = live.iter().find(|other| budget.conflicts_with(other)) {
            return Err(StoreError::Conflict {
                entity: Synced::Budgets.entity(),
                reason: format!(
                    "{} from another device overlaps {}, another {} {} limit on the same spending",
                    budget.id,
                    other.id,
                    budget.period.as_str(),
                    budget.cap.currency().code()
                ),
            });
        }
    }
    Ok(())
}

/// Writes one row from another device: inserted if new, every column replaced if not.
fn write(connection: &Connection, row: &Row) -> Result<(), StoreError> {
    let synced = Synced::of(row);
    let written = match row {
        Row::Account(account) => write_account(connection, account),
        Row::Category(category) => write_category(connection, category),
        Row::Recurring(series) => write_series(connection, series),
        Row::Transaction(transaction) => write_transaction(connection, transaction),
        Row::CategoryRule(rule) => write_rule(connection, rule),
        Row::Budget(budget) => write_budget(connection, budget),
    };
    written.map_err(|failure| match failure {
        Failure::Store(error) => error,
        Failure::Sql(error) if is_unique_violation(&error) => StoreError::Conflict {
            entity: synced.entity(),
            reason: format!(
                "{} from another device would be a second row where one must stand ({error})",
                row.id()
            ),
        },
        Failure::Sql(error) => match refused_by_schema(&error) {
            Some(constraint) => StoreError::Invalid {
                entity: synced.entity(),
                reason: format!(
                    "{} from another device breaks a {constraint} rule of the schema ({error})",
                    row.id()
                ),
            },
            None => StoreError::database(
                format!(
                    "write the {} {} from another device",
                    synced.entity(),
                    row.id()
                ),
                &error,
            ),
        },
    })
}

/// Which kind of schema rule SQLite refused a write for, if it was one a row from another
/// device can break: a value out of range, a missing column, a reference to nothing, or a
/// trigger's veto. Each means the row is wrong, not the store, so the slot it came from is
/// stalled and the others go on.
fn refused_by_schema(error: &rusqlite::Error) -> Option<&'static str> {
    let rusqlite::Error::SqliteFailure(failure, _) = error else {
        return None;
    };
    match failure.extended_code {
        rusqlite::ffi::SQLITE_CONSTRAINT_CHECK => Some("check"),
        rusqlite::ffi::SQLITE_CONSTRAINT_NOTNULL => Some("not-null"),
        rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY => Some(REFERENCE),
        rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER => Some("trigger"),
        _ => None,
    }
}

/// Whether SQLite refused a write for a unique index: one bank reference, one planned date,
/// one budget per scope and start. The row's own id cannot be it: the write is an upsert.
fn is_unique_violation(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _)
            if failure.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
    )
}

/// A write that failed either preparing its values or in SQLite.
enum Failure {
    Store(StoreError),
    Sql(rusqlite::Error),
}

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

/// The four sync columns as stored.
struct Stamps {
    created_at: i64,
    updated_at: i64,
    deleted_at: Option<i64>,
    device_id: String,
}

fn stamps(entity: &'static str, sync: &mt_core::model::SyncMeta) -> Result<Stamps, StoreError> {
    Ok(Stamps {
        created_at: sql::millis_from_instant(entity, sync.created_at)?,
        updated_at: sql::millis_from_instant(entity, sync.updated_at)?,
        deleted_at: sync
            .deleted_at
            .map(|at| sql::millis_from_instant(entity, at))
            .transpose()?,
        device_id: sync.device_id.to_string(),
    })
}

fn write_account(connection: &Connection, account: &Account) -> Result<(), Failure> {
    let entity = Synced::Accounts.entity();
    let sync = stamps(entity, &account.sync)?;
    connection.execute(
        "INSERT INTO accounts (
             id, name, kind, currency, opening_balance_minor, sort_order, archived_at,
             created_at, updated_at, deleted_at, device_id, dirty
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0)
         ON CONFLICT (id) DO UPDATE SET
             name = excluded.name, kind = excluded.kind, currency = excluded.currency,
             opening_balance_minor = excluded.opening_balance_minor,
             sort_order = excluded.sort_order, archived_at = excluded.archived_at,
             created_at = excluded.created_at, updated_at = excluded.updated_at,
             deleted_at = excluded.deleted_at, device_id = excluded.device_id, dirty = 0",
        rusqlite::params![
            account.id.to_string(),
            account.name,
            account.kind.as_str(),
            account.currency.code(),
            account.opening_balance.minor(),
            account.sort_order,
            account
                .archived_at
                .map(|at| sql::millis_from_instant(entity, at))
                .transpose()?,
            sync.created_at,
            sync.updated_at,
            sync.deleted_at,
            sync.device_id,
        ],
    )?;
    Ok(())
}

fn write_category(connection: &Connection, category: &Category) -> Result<(), Failure> {
    let sync = stamps(Synced::Categories.entity(), &category.sync)?;
    connection.execute(
        "INSERT INTO categories (
             id, name, parent_id, kind, icon, is_system, sort_order,
             created_at, updated_at, deleted_at, device_id, dirty
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0)
         ON CONFLICT (id) DO UPDATE SET
             name = excluded.name, parent_id = excluded.parent_id, kind = excluded.kind,
             icon = excluded.icon, is_system = excluded.is_system,
             sort_order = excluded.sort_order,
             created_at = excluded.created_at, updated_at = excluded.updated_at,
             deleted_at = excluded.deleted_at, device_id = excluded.device_id, dirty = 0",
        rusqlite::params![
            category.id.to_string(),
            category.name,
            category.parent_id.map(|id| id.to_string()),
            category.kind.as_str(),
            category.icon,
            category.is_system,
            category.sort_order,
            sync.created_at,
            sync.updated_at,
            sync.deleted_at,
            sync.device_id,
        ],
    )?;
    Ok(())
}

fn write_series(connection: &Connection, series: &RecurringRule) -> Result<(), Failure> {
    let entity = Synced::Recurring.entity();
    let sync = stamps(entity, &series.sync)?;
    // `generated_through` is NULL for a new series and untouched for a known one: how far
    // this device has written the series is its own business.
    connection.execute(
        "INSERT INTO recurring (
             id, name, account_id, direction, amount_minor, currency, category_id, label,
             counterparty, freq, interval, by_month_day, by_weekday, starts_on, ends_on,
             generated_through, timezone, created_at, updated_at, deleted_at, device_id, dirty
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                   NULL, ?16, ?17, ?18, ?19, ?20, 0)
         ON CONFLICT (id) DO UPDATE SET
             name = excluded.name, account_id = excluded.account_id,
             direction = excluded.direction, amount_minor = excluded.amount_minor,
             currency = excluded.currency, category_id = excluded.category_id,
             label = excluded.label, counterparty = excluded.counterparty,
             freq = excluded.freq, interval = excluded.interval,
             by_month_day = excluded.by_month_day, by_weekday = excluded.by_weekday,
             starts_on = excluded.starts_on, ends_on = excluded.ends_on,
             timezone = excluded.timezone,
             created_at = excluded.created_at, updated_at = excluded.updated_at,
             deleted_at = excluded.deleted_at, device_id = excluded.device_id, dirty = 0",
        rusqlite::params![
            series.id.to_string(),
            series.name,
            series.account_id.to_string(),
            series.direction.as_str(),
            series.amount.minor(),
            series.amount.currency().code(),
            series.category_id.map(|id| id.to_string()),
            series.label,
            series.counterparty,
            series.freq.as_str(),
            series.interval,
            series.by_month_day,
            series.by_weekday,
            sql::date_text(entity, series.starts_on)?,
            series
                .ends_on
                .map(|day| sql::date_text(entity, day))
                .transpose()?,
            series.timezone,
            sync.created_at,
            sync.updated_at,
            sync.deleted_at,
            sync.device_id,
        ],
    )?;
    Ok(())
}

fn write_transaction(connection: &Connection, row: &Transaction) -> Result<(), Failure> {
    let entity = Synced::Transactions.entity();
    let sync = stamps(entity, &row.sync)?;
    connection.execute(
        "INSERT INTO transactions (
             id, account_id, direction, amount_minor, currency, booked_at,
             category_id, label, counterparty, note, status, source,
             source_ref, external_id, recurring_id, transfer_id,
             created_at, updated_at, deleted_at, device_id, counted_minor, dirty
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                   ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, 0)
         ON CONFLICT (id) DO UPDATE SET
             account_id = excluded.account_id, direction = excluded.direction,
             amount_minor = excluded.amount_minor, currency = excluded.currency,
             booked_at = excluded.booked_at, category_id = excluded.category_id,
             label = excluded.label, counterparty = excluded.counterparty,
             note = excluded.note, status = excluded.status, source = excluded.source,
             source_ref = excluded.source_ref, external_id = excluded.external_id,
             recurring_id = excluded.recurring_id, transfer_id = excluded.transfer_id,
             created_at = excluded.created_at, updated_at = excluded.updated_at,
             deleted_at = excluded.deleted_at, device_id = excluded.device_id,
             counted_minor = excluded.counted_minor, dirty = 0",
        rusqlite::params![
            row.id.to_string(),
            row.account_id.to_string(),
            row.direction.as_str(),
            row.amount.minor(),
            row.amount.currency().code(),
            sql::millis_from_instant(entity, row.booked_at)?,
            row.category_id.map(|id| id.to_string()),
            row.label,
            row.counterparty,
            row.note,
            row.status.as_str(),
            row.source.as_str(),
            row.source_ref,
            row.external_id,
            row.recurring_id.map(|id| id.to_string()),
            row.transfer_id.map(|id| id.to_string()),
            sync.created_at,
            sync.updated_at,
            sync.deleted_at,
            sync.device_id,
            row.counted.map(|counted| counted.minor()),
        ],
    )?;
    Ok(())
}

fn write_rule(connection: &Connection, rule: &CategoryRule) -> Result<(), Failure> {
    let sync = stamps(Synced::CategoryRules.entity(), &rule.sync)?;
    connection.execute(
        "INSERT INTO category_rules (
             id, pattern, matched_field, category_id, priority, is_regex, enabled, origin,
             pack_id, created_at, updated_at, deleted_at, device_id, dirty
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 0)
         ON CONFLICT (id) DO UPDATE SET
             pattern = excluded.pattern, matched_field = excluded.matched_field,
             category_id = excluded.category_id, priority = excluded.priority,
             is_regex = excluded.is_regex, enabled = excluded.enabled,
             origin = excluded.origin, pack_id = excluded.pack_id,
             created_at = excluded.created_at, updated_at = excluded.updated_at,
             deleted_at = excluded.deleted_at, device_id = excluded.device_id, dirty = 0",
        rusqlite::params![
            rule.id.to_string(),
            rule.pattern,
            rule.matched_field.as_str(),
            rule.category_id.to_string(),
            rule.priority,
            rule.is_regex,
            rule.enabled,
            rule.origin.as_str(),
            rule.pack_id.map(|id| id.to_string()),
            sync.created_at,
            sync.updated_at,
            sync.deleted_at,
            sync.device_id,
        ],
    )?;
    Ok(())
}

fn write_budget(connection: &Connection, budget: &Budget) -> Result<(), Failure> {
    let entity = Synced::Budgets.entity();
    let sync = stamps(entity, &budget.sync)?;
    connection.execute(
        "INSERT INTO budgets (
             id, category_id, period, cap_minor, currency, starts_on, ends_on, warn_at_bps,
             created_at, updated_at, deleted_at, device_id, dirty
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0)
         ON CONFLICT (id) DO UPDATE SET
             category_id = excluded.category_id, period = excluded.period,
             cap_minor = excluded.cap_minor, currency = excluded.currency,
             starts_on = excluded.starts_on, ends_on = excluded.ends_on,
             warn_at_bps = excluded.warn_at_bps,
             created_at = excluded.created_at, updated_at = excluded.updated_at,
             deleted_at = excluded.deleted_at, device_id = excluded.device_id, dirty = 0",
        rusqlite::params![
            budget.id.to_string(),
            budget.category_id.map(|id| id.to_string()),
            budget.period.as_str(),
            budget.cap.minor(),
            budget.cap.currency().code(),
            sql::date_text(entity, budget.starts_on)?,
            budget
                .ends_on
                .map(|day| sql::date_text(entity, day))
                .transpose()?,
            budget.warn_at_bps,
            sync.created_at,
            sync.updated_at,
            sync.deleted_at,
            sync.device_id,
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashSet};

    use super::Synced;
    use crate::clock::SystemClock;
    use crate::open::Store;

    /// The hand-kept map of which synced tables point at which, checked against SQLite's
    /// own list of foreign keys, so a migration that adds one cannot leave it stale.
    #[test]
    fn the_tables_pointing_at_each_synced_table_match_the_schema() {
        let directory = tempfile::TempDir::new().unwrap();
        let store = Store::open_with(
            &directory.path().join("ledger.db"),
            &[7; crate::open::KEY_LEN],
            std::sync::Arc::new(SystemClock),
        )
        .unwrap();
        let connection = store.connection().unwrap();
        let names: HashSet<&str> = Synced::IN_ORDER
            .iter()
            .map(|synced| synced.name())
            .collect();
        for parent in Synced::IN_ORDER {
            let from_schema: BTreeSet<String> = Synced::IN_ORDER
                .iter()
                .map(|child| child.name())
                .filter(|child| {
                    connection
                        .prepare(&format!(
                            "SELECT \"table\" FROM pragma_foreign_key_list('{child}')"
                        ))
                        .unwrap()
                        .query_map([], |row| row.get::<_, String>(0))
                        .unwrap()
                        .any(|target| target.unwrap() == parent.name())
                })
                .map(str::to_owned)
                .collect();
            let kept: BTreeSet<String> = parent
                .pointed_at_by()
                .iter()
                .map(|child| child.name().to_owned())
                .collect();
            assert!(kept.iter().all(|child| names.contains(child.as_str())));
            assert_eq!(kept, from_schema, "tables pointing at {}", parent.name());
        }
    }
}
