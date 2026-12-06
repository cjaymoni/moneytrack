//! Counts: keeping each adjustment's amount the gap to what was counted.
//!
//! An adjustment records what a person counted in an account (`counted_minor`); its
//! `direction` and `amount_minor` are worked out from the rows before it by
//! [`mt_core::ledger::settle_counts`]. They are derived, like a series' `generated_through`:
//! working them out again is not an edit, so it stamps nothing and sends nothing. Every
//! device holding the same rows works out the same amounts.

use std::collections::HashMap;

use mt_core::ids::AccountId;
use mt_core::ledger::{Settled, settle_counts};
use mt_core::model::{Account, Transaction};
use rusqlite::Connection;

use crate::error::StoreError;
use crate::repo::{accounts, transactions};

/// The accounts with a live count: the only ones whose adjustments can need working out.
const COUNTED_ACCOUNTS: &str = "SELECT DISTINCT account_id FROM transactions
     WHERE counted_minor IS NOT NULL AND deleted_at IS NULL";

/// Works out every count's adjustment again and writes the ones that moved, in one
/// transaction. Returns whether any did.
///
/// # Errors
/// [`StoreError::Rule`] if an account's rows will not walk, [`StoreError::UnreadableRow`],
/// or [`StoreError::Database`].
pub(crate) fn settle(connection: &Connection) -> Result<bool, StoreError> {
    let transaction = connection
        .unchecked_transaction()
        .map_err(|error| StoreError::database("begin settling counts", &error))?;
    let moved = settle_in(&transaction)?;
    if !moved.is_empty() {
        write(&transaction, &moved)?;
    }
    transaction
        .commit()
        .map_err(|error| StoreError::database("commit settled counts", &error))?;
    Ok(!moved.is_empty())
}

/// The adjustments that must change, across every counted account.
fn settle_in(connection: &Connection) -> Result<Vec<Settled>, StoreError> {
    let counted: Vec<Account> = query(
        connection,
        &format!("SELECT * FROM accounts WHERE id IN ({COUNTED_ACCOUNTS})"),
        accounts::read,
    )?;
    if counted.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<Transaction> = query(
        connection,
        &format!(
            "SELECT * FROM transactions
             WHERE deleted_at IS NULL AND account_id IN ({COUNTED_ACCOUNTS})"
        ),
        transactions::read,
    )?;
    let mut by_account: HashMap<AccountId, Vec<Transaction>> = HashMap::new();
    for row in rows {
        by_account.entry(row.account_id).or_default().push(row);
    }
    let mut moved = Vec::new();
    for account in counted {
        let rows = by_account.remove(&account.id).unwrap_or_default();
        let settled = settle_counts(&account, &rows).map_err(|reason| StoreError::Rule {
            rule: "count",
            reason: format!("account {}: {reason}", account.id),
        })?;
        moved.extend(settled);
    }
    Ok(moved)
}

/// Writes the worked-out amounts. Not an edit: no stamp moves and nothing is marked to send.
fn write(connection: &Connection, moved: &[Settled]) -> Result<(), StoreError> {
    let mut update = connection
        .prepare("UPDATE transactions SET direction = ?2, amount_minor = ?3 WHERE id = ?1")
        .map_err(|error| StoreError::database("prepare settling a count", &error))?;
    for settled in moved {
        update
            .execute(rusqlite::params![
                settled.id.to_string(),
                settled.direction.as_str(),
                settled.amount.minor()
            ])
            .map_err(|error| {
                StoreError::database(format!("settle count {}", settled.id), &error)
            })?;
    }
    Ok(())
}

/// Runs `sql` and reads every row with `read`.
fn query<T>(
    connection: &Connection,
    sql: &str,
    read: fn(&rusqlite::Row<'_>) -> Result<T, StoreError>,
) -> Result<Vec<T>, StoreError> {
    let mut statement = connection
        .prepare(sql)
        .map_err(|error| StoreError::database("prepare reading counted accounts", &error))?;
    let found = statement
        .query_map([], |row| Ok(read(row)))
        .map_err(|error| StoreError::database("read counted accounts", &error))?;
    let mut rows = Vec::new();
    for row in found {
        rows.push(row.map_err(|error| StoreError::database("read a counted row", &error))??);
    }
    Ok(rows)
}

/// One row as revision 4's fill-in needs it.
struct Walked {
    id: String,
    account_id: String,
    signed_minor: i64,
    /// Confirmed and not deleted: it moves the balance.
    is_walked: bool,
    is_adjustment: bool,
}

/// Revision 4's own step: gives every adjustment written before it the count it settled,
/// inside the caller's transaction.
///
/// The count is the balance the adjustment left its account at, walking confirmed live
/// rows in the walk's order, so no balance moves. A deleted or pending adjustment does not
/// move the balance, and gets the balance it would have left.
///
/// # Errors
/// [`StoreError::Rule`] if a balance overflows, or [`StoreError::Database`].
pub(crate) fn fill_in_counts(connection: &Connection) -> Result<(), StoreError> {
    let openings: HashMap<String, i64> = {
        let mut statement = connection
            .prepare("SELECT id, opening_balance_minor FROM accounts")
            .map_err(|error| StoreError::database("prepare reading openings", &error))?;
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|error| StoreError::database("read openings", &error))?;
        rows.collect::<Result<_, _>>()
            .map_err(|error| StoreError::database("read an opening", &error))?
    };
    // The walk's order: booked_at, a count after the rest at one instant, then id. A UUID's
    // lowercase text sorts as its bytes do, which is the order mt-core compares ids in.
    let rows: Vec<Walked> = {
        let mut statement = connection
            .prepare(
                "SELECT id, account_id,
                        CASE direction WHEN 'in' THEN amount_minor ELSE -amount_minor END,
                        status = 'confirmed' AND deleted_at IS NULL,
                        source = 'adjustment'
                 FROM transactions
                 WHERE account_id IN (SELECT account_id FROM transactions
                                      WHERE source = 'adjustment')
                 ORDER BY account_id, booked_at, source = 'adjustment', id",
            )
            .map_err(|error| StoreError::database("prepare reading adjustments", &error))?;
        let found = statement
            .query_map([], |row| {
                Ok(Walked {
                    id: row.get(0)?,
                    account_id: row.get(1)?,
                    signed_minor: row.get(2)?,
                    is_walked: row.get(3)?,
                    is_adjustment: row.get(4)?,
                })
            })
            .map_err(|error| StoreError::database("read adjustments", &error))?;
        found
            .collect::<Result<_, _>>()
            .map_err(|error| StoreError::database("read an adjustment", &error))?
    };
    let overflow = |id: &str| StoreError::Rule {
        rule: "count",
        reason: format!("the balance overflowed at transaction {id}"),
    };
    let mut fill = connection
        .prepare("UPDATE transactions SET counted_minor = ?2 WHERE id = ?1")
        .map_err(|error| StoreError::database("prepare filling in a count", &error))?;
    let mut account = None;
    let mut balance = 0_i64;
    for row in &rows {
        if account != Some(row.account_id.as_str()) {
            account = Some(row.account_id.as_str());
            balance = *openings
                .get(&row.account_id)
                .ok_or_else(|| StoreError::Rule {
                    rule: "count",
                    reason: format!("transaction {} names an account that is not there", row.id),
                })?;
        }
        let after = balance
            .checked_add(row.signed_minor)
            .ok_or_else(|| overflow(&row.id))?;
        if row.is_adjustment {
            fill.execute(rusqlite::params![row.id, after])
                .map_err(|error| {
                    StoreError::database(format!("fill in the count of {}", row.id), &error)
                })?;
        }
        if row.is_walked {
            balance = after;
        }
    }
    Ok(())
}
