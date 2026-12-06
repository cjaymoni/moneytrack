//! Revision 3's own step: giving rows every device makes the same way the ids they now get.
//!
//! Two kinds of row are made by every device rather than by one: a series' planned rows,
//! and the starting categories. Each now has an id every device derives
//! (`mt_core::recurrence::planned_row_id`, `mt_core::starters::starter_id`), and one nobody
//! has touched carries an early stamp and no device, so every device holds the same copy and
//! none sends it. Rows written before that had random ids and the moment they were written.
//! Left so, a device joining the ledger would hold two of each, or bring back one a person
//! deleted. So each is renamed, the rows pointing at it follow, and an untouched one is
//! stamped as it would be now; an edited one stays an edit, still to be sent.
//!
//! Planned rows: named by their series and the local day they are on now, so a row moved to
//! another day takes that day's name. Where two rows of one series fall on one day (a
//! deleted one and a live one), the live one takes the name and the other keeps its id; so
//! does a row of a series in a zone this build cannot read.
//!
//! Starters: found by how they were seeded — together, at one moment before any other
//! category, at the top level, in the starter list's order — so one renamed since is still
//! found. A ledger whose first categories do not have that shape is left as it is.

use std::collections::{HashMap, HashSet};

use mt_core::enums::CategoryKind;
use mt_core::ids::NO_DEVICE;
use mt_core::recurrence::planned_row_id;
use mt_core::starters::{self, SEEDED_AT, starter_id};
use mt_core::zone::{Zone, series_zone};
use rusqlite::Connection;

use crate::error::StoreError;
use crate::sql::{self, Reader};

/// For error messages.
const ENTITY: &str = "renamed row";

/// What points at a planned row: (table, column).
const POINTING_AT_TRANSACTIONS: &[(&str, &str)] = &[
    ("inbox_items", "transaction_id"),
    ("inbox_items", "duplicate_of"),
    ("attachments", "transaction_id"),
];

/// What points at a category: (table, column).
const POINTING_AT_CATEGORIES: &[(&str, &str)] = &[
    ("categories", "parent_id"),
    ("recurring", "category_id"),
    ("transactions", "category_id"),
    ("category_rules", "category_id"),
    ("budgets", "category_id"),
    ("inbox_items", "category_id"),
];

/// One row to rename.
struct Rename {
    old: String,
    new: String,
    /// Never edited since it was made: it takes `stamp` and no device, and is not sent.
    is_untouched: bool,
    /// When an untouched copy says it was written, in milliseconds. An edited row is kept
    /// later than this.
    stamp: i64,
}

/// Renames the planned rows and the starters written before revision 3, inside the
/// caller's transaction.
///
/// # Errors
/// [`StoreError::Database`] if a statement fails, or [`StoreError::UnreadableRow`].
pub(crate) fn rekey_shared_rows(connection: &Connection) -> Result<(), StoreError> {
    let planned = planned_renames(connection)?;
    rename(
        connection,
        "transactions",
        POINTING_AT_TRANSACTIONS,
        &planned,
    )?;
    let starters = starter_renames(connection)?;
    rename(connection, "categories", POINTING_AT_CATEGORIES, &starters)
}

/// One series row as the rename needs it.
struct PlannedRow {
    id: String,
    series: mt_core::ids::RecurringId,
    booked_at: time::OffsetDateTime,
    timezone: String,
    series_created: i64,
    is_untouched: bool,
}

/// The renames for every row that belongs to a series, deleted ones too.
fn planned_renames(connection: &Connection) -> Result<Vec<Rename>, StoreError> {
    // Live rows first: where a deleted row and a live one share a day, the live one is the
    // payment, and takes the name.
    let rows = read_all(
        connection,
        "SELECT t.id, t.recurring_id, t.booked_at, r.timezone, r.created_at AS series_created,
                (t.status = 'pending' AND t.source = 'recurring' AND t.deleted_at IS NULL
                 AND t.updated_at = t.created_at) AS untouched
         FROM transactions t JOIN recurring r ON r.id = t.recurring_id
         ORDER BY t.deleted_at IS NOT NULL, t.id",
        |row| {
            let reader = Reader::new(ENTITY, row)?;
            Ok(PlannedRow {
                id: reader.text("id")?,
                series: reader.id("recurring_id")?,
                booked_at: reader.instant("booked_at")?,
                timezone: reader.text("timezone")?,
                series_created: reader.integer("series_created")?,
                is_untouched: reader.flag("untouched")?,
            })
        },
    )?;
    let mut taken: HashSet<String> = rows.iter().map(|row| row.id.clone()).collect();
    let mut renames = Vec::new();
    for row in rows {
        let Some(zone) = series_zone(&row.timezone) else {
            continue;
        };
        let new = planned_row_id(row.series, zone.local_date(row.booked_at)).to_string();
        if taken.insert(new.clone()) {
            renames.push(Rename {
                old: row.id,
                new,
                is_untouched: row.is_untouched,
                stamp: row.series_created,
            });
        }
    }
    Ok(renames)
}

/// One category as the rename needs it.
struct CategoryRow {
    id: String,
    kind: CategoryKind,
    is_top_level: bool,
    is_system: bool,
    sort_order: i64,
    created_at: i64,
    is_unedited: bool,
}

/// The renames for the starters a build before revision 3 seeded, if this ledger has them.
fn starter_renames(connection: &Connection) -> Result<Vec<Rename>, StoreError> {
    let rows = read_all(
        connection,
        "SELECT id, kind, parent_id IS NULL AS top_level, is_system, sort_order,
                created_at, (deleted_at IS NULL AND updated_at = created_at) AS unedited
         FROM categories",
        |row| {
            let reader = Reader::new(ENTITY, row)?;
            Ok(CategoryRow {
                id: reader.text("id")?,
                kind: reader.variant("kind")?,
                is_top_level: reader.flag("top_level")?,
                is_system: reader.flag("is_system")?,
                sort_order: reader.integer("sort_order")?,
                created_at: reader.integer("created_at")?,
                is_unedited: reader.flag("unedited")?,
            })
        },
    )?;
    let Some(seeded_at) = rows.iter().map(|row| row.created_at).min() else {
        return Ok(Vec::new());
    };
    let seeded: HashMap<i64, &CategoryRow> = rows
        .iter()
        .filter(|row| row.created_at == seeded_at && row.is_top_level && !row.is_system)
        .map(|row| (row.sort_order, row))
        .collect();
    let mut found = Vec::new();
    for (order, starter) in starters::CATEGORIES.iter().enumerate() {
        let order = i64::try_from(order).unwrap_or(i64::MAX);
        match seeded.get(&order) {
            Some(row) if row.kind == starter.kind => found.push((*row, starter)),
            // Not the seeded shape: whatever these are, they are not ours to rename.
            _ => return Ok(Vec::new()),
        }
    }
    let taken: HashSet<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    let stamp = sql::millis_from_instant(ENTITY, SEEDED_AT)?;
    Ok(found
        .into_iter()
        .filter_map(|(row, starter)| {
            let new = starter_id(starter.key).to_string();
            (!taken.contains(new.as_str())).then(|| Rename {
                old: row.id.clone(),
                new,
                // Any rename or deletion, even a name changed and changed back, moved the
                // row's stamp.
                is_untouched: row.is_unedited,
                stamp,
            })
        })
        .collect())
}

/// Runs `sql` and reads every row with `read`.
fn read_all<T>(
    connection: &Connection,
    sql: &str,
    read: impl Fn(&rusqlite::Row<'_>) -> Result<T, StoreError>,
) -> Result<Vec<T>, StoreError> {
    let mut statement = connection
        .prepare(sql)
        .map_err(|error| StoreError::database("prepare the rows to rename", &error))?;
    let found = statement
        .query_map([], |row| Ok(read(row)))
        .map_err(|error| StoreError::database("list the rows to rename", &error))?;
    let mut rows = Vec::new();
    for row in found {
        rows.push(row.map_err(|error| StoreError::database("read a row to rename", &error))??);
    }
    Ok(rows)
}

/// Renames rows of `table`, restamps them, and moves every reference in `pointing_at`.
///
/// The renames go into a scratch table, so each change is one statement over all of them.
/// References are checked at the commit, when every row pointing at a renamed one has
/// followed it. `table` and `pointing_at` are this module's constants, never input.
fn rename(
    connection: &Connection,
    table: &str,
    pointing_at: &[(&str, &str)],
    renames: &[Rename],
) -> Result<(), StoreError> {
    if renames.is_empty() {
        return Ok(());
    }
    let run = |sql: &str, operation: &str| {
        connection
            .execute_batch(sql)
            .map_err(|error| StoreError::database(format!("{operation} in {table}"), &error))
    };
    run(
        "PRAGMA defer_foreign_keys = ON;
         CREATE TEMP TABLE renames (
             old TEXT PRIMARY KEY, new TEXT NOT NULL UNIQUE,
             untouched INTEGER NOT NULL, stamp INTEGER NOT NULL
         );",
        "begin renaming",
    )?;
    {
        let mut insert = connection
            .prepare("INSERT INTO renames (old, new, untouched, stamp) VALUES (?1, ?2, ?3, ?4)")
            .map_err(|error| StoreError::database("prepare the renames", &error))?;
        for rename in renames {
            insert
                .execute(rusqlite::params![
                    rename.old,
                    rename.new,
                    rename.is_untouched,
                    rename.stamp
                ])
                .map_err(|error| StoreError::database("list a rename", &error))?;
        }
    }
    // An untouched row takes the stamp every device gives it, and no device, and is not
    // sent. Anything else is an edit, and must stay later than an untouched copy anywhere.
    connection
        .execute(
            &format!(
                "UPDATE {table} SET
                     created_at = CASE WHEN r.untouched THEN r.stamp ELSE {table}.created_at END,
                     updated_at = CASE WHEN r.untouched THEN r.stamp
                                       ELSE max({table}.updated_at, r.stamp + 1) END,
                     device_id = CASE WHEN r.untouched THEN ?1 ELSE {table}.device_id END,
                     dirty = CASE WHEN r.untouched THEN 0 ELSE {table}.dirty END
                 FROM renames r WHERE {table}.id = r.old"
            ),
            [NO_DEVICE.to_string()],
        )
        .map_err(|error| StoreError::database(format!("restamp the renamed {table}"), &error))?;
    let mut moves = format!(
        "UPDATE {table} SET id = (SELECT new FROM renames WHERE old = id)
             WHERE id IN (SELECT old FROM renames);"
    );
    for (pointing, column) in pointing_at {
        moves.push_str(&format!(
            "UPDATE {pointing} SET {column} = (SELECT new FROM renames WHERE old = {column})
                 WHERE {column} IN (SELECT old FROM renames);"
        ));
    }
    moves.push_str("DROP TABLE renames;");
    run(&moves, "rename the rows")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{POINTING_AT_CATEGORIES, POINTING_AT_TRANSACTIONS};
    use crate::clock::SystemClock;
    use crate::open::Store;

    /// Every (table, column) whose foreign key points at `parent`, from SQLite itself.
    fn pointing_at(connection: &rusqlite::Connection, parent: &str) -> BTreeSet<(String, String)> {
        let tables: Vec<String> = connection
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let mut found = BTreeSet::new();
        for table in tables {
            let mut statement = connection
                .prepare(&format!(
                    "SELECT \"from\" FROM pragma_foreign_key_list('{table}') WHERE \"table\" = ?1"
                ))
                .unwrap();
            for column in statement
                .query_map([parent], |row| row.get::<_, String>(0))
                .unwrap()
            {
                found.insert((table.clone(), column.unwrap()));
            }
        }
        found
    }

    fn kept(list: &[(&str, &str)]) -> BTreeSet<(String, String)> {
        list.iter()
            .map(|(table, column)| ((*table).to_owned(), (*column).to_owned()))
            .collect()
    }

    /// A rename that missed a reference would leave rows pointing at nothing, refused only
    /// at the commit, with the migration and the app's opening failing with it.
    #[test]
    fn every_reference_to_a_renamed_row_is_moved() {
        let directory = tempfile::TempDir::new().unwrap();
        let store = Store::open_with(
            &directory.path().join("ledger.db"),
            &[7; crate::open::KEY_LEN],
            std::sync::Arc::new(SystemClock),
        )
        .unwrap();
        let connection = store.connection().unwrap();

        assert_eq!(
            kept(POINTING_AT_TRANSACTIONS),
            pointing_at(&connection, "transactions")
        );
        assert_eq!(
            kept(POINTING_AT_CATEGORIES),
            pointing_at(&connection, "categories")
        );
    }
}
