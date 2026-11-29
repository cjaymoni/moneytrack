//! Sorting: filing a group of uncategorised rows at once, and learning the rule that files
//! the next ones the same way. Rules are learned here rather than written by hand, as on
//! the server; they only ever propose a category for rows still to come, and never re-file
//! rows already in the ledger.

use std::collections::HashSet;

use mt_core::enums::{MatchedField, RuleOrigin};
use mt_core::ids::{CategoryId, CategoryRuleId, TxId};
use mt_core::model::{CategoryRule, SyncMeta, Transaction};
use uuid::Uuid;

use crate::change::Table;
use crate::error::StoreError;
use crate::open::Store;
use crate::repo::{categories, transactions};
use crate::sql;

/// The table, for error messages.
const ENTITY: &str = "sorting";

/// The most rows one filing may name, as on the server.
pub const MOST_FILED: usize = 500;

/// The longest a learned pattern may be, as the schema allows.
const MOST_PATTERN_CHARS: usize = 500;

/// Where a learned rule sits among the others: after any a pack shipped with a lower number.
pub const LEARNED_PRIORITY: i32 = 100;

/// "File future rows from this payee the same way": the field to match and what to match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lesson {
    /// The counterparty or the label; nothing else is learned from a sorting.
    pub matched_field: MatchedField,
    /// What it held, matched as a case-insensitive substring.
    pub pattern: String,
}

impl Store {
    /// Files every row in `ids` under `category`, or under none, and, given a [`Lesson`],
    /// learns a rule that files future rows the same way. All in one transaction. Returns
    /// how many rows changed.
    ///
    /// A learned rule replaces an existing one on the same field and text rather than
    /// sitting beside it, so correcting a payee twice leaves one rule, the newest.
    ///
    /// # Errors
    /// [`StoreError::Invalid`] for no rows or too many, a row named twice, a lesson without a
    /// category or with an unusable pattern, a category of the other kind for any row, or a
    /// leg of a transfer; [`StoreError::NotFound`] for a row or category that does not
    /// exist; or [`StoreError::Database`]. One bad row refuses the whole filing.
    pub fn file_many(
        &self,
        ids: &[TxId],
        category: Option<CategoryId>,
        lesson: Option<&Lesson>,
    ) -> Result<usize, StoreError> {
        if ids.is_empty() || ids.len() > MOST_FILED {
            return Err(invalid(&format!("expected 1 to {MOST_FILED} transactions")));
        }
        let mut seen = HashSet::new();
        if !ids.iter().all(|id| seen.insert(*id)) {
            return Err(invalid("the same transaction is listed twice"));
        }
        let lesson = lesson
            .map(|lesson| check_lesson(lesson, category))
            .transpose()?;

        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let mut connection = self.connection()?;
        let rows: Vec<Transaction> = ids
            .iter()
            .map(|id| transactions::one(&connection, *id))
            .collect::<Result<_, _>>()?;
        // The category is read once; each row only has to be of its kind.
        let filed_under = category
            .map(|id| categories::name_and_kind(&connection, id))
            .transpose()?;
        for row in &rows {
            if row.transfer_id.is_some() {
                return Err(invalid(
                    "a transfer between your own accounts is not filed under a category",
                ));
            }
            if let Some((name, kind)) = &filed_under {
                if *kind != row.direction.category_kind() {
                    return Err(StoreError::Invalid {
                        entity: "category",
                        reason: format!("“{name}” is for a different kind of money from this row"),
                    });
                }
            }
        }

        let device = self.device_id();
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin a filing", &error))?;
        let mut changed = 0;
        for row in &rows {
            let stamped = sql::millis_from_instant(ENTITY, now.max(row.sync.updated_at))?;
            changed += transaction
                .execute(
                    "UPDATE transactions SET category_id = ?2, updated_at = ?3, device_id = ?4, dirty = 1
                     WHERE id = ?1 AND deleted_at IS NULL",
                    rusqlite::params![row.id.to_string(), category.map(|id| id.to_string()), stamped, device.to_string()],
                )
                .map_err(|error| StoreError::database("file a transaction", &error))?;
        }
        if let (Some((field, pattern)), Some(category)) = (&lesson, category) {
            learn(&transaction, *field, pattern, category, now, device)?;
        }
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit a filing", &error))?;
        drop(connection);
        let mut tables = vec![Table::Transactions];
        if lesson.is_some() {
            tables.push(Table::CategoryRules);
        }
        self.published(&tables)?;
        Ok(changed)
    }

    /// Every live row filed under no category, oldest first, transfers left out: a transfer
    /// is netted, never filed, so it is not waiting to be sorted.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the query fails, or [`StoreError::UnreadableRow`].
    pub fn uncategorised(&self) -> Result<Vec<Transaction>, StoreError> {
        transactions::uncategorised(&*self.connection()?)
    }
}

fn invalid(reason: &str) -> StoreError {
    StoreError::Invalid {
        entity: ENTITY,
        reason: reason.to_owned(),
    }
}

/// A lesson that can be learned: a category to learn it under, a field a sorting groups by,
/// and a pattern within the schema's limits, trimmed.
fn check_lesson(
    lesson: &Lesson,
    category: Option<CategoryId>,
) -> Result<(MatchedField, String), StoreError> {
    if category.is_none() {
        return Err(invalid("there is no category to remember the payee under"));
    }
    if !matches!(
        lesson.matched_field,
        MatchedField::Counterparty | MatchedField::Label
    ) {
        return Err(invalid(
            "a payee is remembered by its counterparty or its label",
        ));
    }
    let pattern = lesson.pattern.trim();
    let length = pattern.chars().count();
    if length == 0 || length > MOST_PATTERN_CHARS {
        return Err(invalid(&format!(
            "expected a payee of 1 to {MOST_PATTERN_CHARS} characters"
        )));
    }
    Ok((lesson.matched_field, pattern.to_owned()))
}

/// Learns a rule: re-points every one of the person's own plain rules on the same field and
/// text, or writes a new one, as the server does.
///
/// The text is compared in Rust with Unicode case folding, the way the matcher reads it:
/// SQLite's `lower()` folds ASCII only, so "ÉCOBANK" and "écobank" would look like two
/// payees, a second rule would be written, and the older one would keep winning.
fn learn(
    connection: &rusqlite::Connection,
    field: MatchedField,
    pattern: &str,
    category: CategoryId,
    now: time::OffsetDateTime,
    device: mt_core::ids::DeviceId,
) -> Result<(), StoreError> {
    let stamped = sql::millis_from_instant(ENTITY, now)?;
    let wanted = pattern.trim().to_lowercase();
    let same: Vec<String> = {
        let mut statement = connection
            .prepare(
                "SELECT id, pattern FROM category_rules
                 WHERE deleted_at IS NULL AND origin = 'user' AND is_regex = 0 AND matched_field = ?1",
            )
            .map_err(|error| StoreError::database("prepare the rules to learn into", &error))?;
        let rows = statement
            .query_map([field.as_str()], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|error| StoreError::database("list the rules to learn into", &error))?;
        let mut same = Vec::new();
        for row in rows {
            let (id, existing) =
                row.map_err(|error| StoreError::database("read a rule to learn into", &error))?;
            if existing.trim().to_lowercase() == wanted {
                same.push(id);
            }
        }
        same
    };
    if !same.is_empty() {
        for id in &same {
            connection
                .execute(
                    "UPDATE category_rules SET category_id = ?2, updated_at = max(updated_at, ?3), device_id = ?4, dirty = 1
                     WHERE id = ?1",
                    rusqlite::params![id, category.to_string(), stamped, device.to_string()],
                )
                .map_err(|error| StoreError::database("re-point a learned rule", &error))?;
        }
        return Ok(());
    }
    let rule = CategoryRule {
        id: CategoryRuleId::from(Uuid::now_v7()),
        pattern: pattern.to_owned(),
        matched_field: field,
        category_id: category,
        priority: LEARNED_PRIORITY,
        is_regex: false,
        enabled: true,
        origin: RuleOrigin::User,
        pack_id: None,
        sync: SyncMeta {
            created_at: now,
            updated_at: now,
            deleted_at: None,
            device_id: device,
        },
    };
    rule.validate()
        .map_err(|reason| StoreError::invalid("category rule", &reason))?;
    connection
        .execute(
            "INSERT INTO category_rules (
                 id, pattern, matched_field, category_id, priority, is_regex, enabled, origin,
                 pack_id, created_at, updated_at, deleted_at, device_id
             ) VALUES (?1, ?2, ?3, ?4, ?5, 0, 1, 'user', NULL, ?6, ?6, NULL, ?7)",
            rusqlite::params![
                rule.id.to_string(),
                rule.pattern,
                rule.matched_field.as_str(),
                rule.category_id.to_string(),
                rule.priority,
                stamped,
                rule.sync.device_id.to_string(),
            ],
        )
        .map_err(|error| StoreError::database("learn a rule", &error))?;
    Ok(())
}
