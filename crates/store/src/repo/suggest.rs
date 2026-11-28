//! The category to propose for a row someone is typing: `mt-core`'s ladder, run over this
//! device's own rules and history.
//!
//! The ladder is the core's; what is here is reading its inputs and one rule of the
//! store's own. A row's history can point at a category that has since been deleted, or at
//! one of the other kind — money in once filed under spending — and proposing either would
//! be proposing a mistake, so those verdicts are dropped rather than offered.

use std::collections::HashMap;

use mt_core::categorise::{self, HistoryIndex, RuleSet, Subject, Verdict};
use mt_core::enums::{CategoryKind, Direction};
use mt_core::ids::CategoryId;
use mt_core::model::{CategoryRule, SyncMeta};

use crate::error::StoreError;
use crate::open::Store;
use crate::repo::transactions;
use crate::sql::Reader;

/// The table, for error messages.
const ENTITY: &str = "category rule";

/// What the ladder proposes for a row being typed, and what it had to skip to say so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// The verdict: [`Verdict::unmatched`] when there is nothing worth proposing.
    pub verdict: Verdict,
    /// Stored rules that would not compile, one message each. Reported, never swallowed: a
    /// rule that silently stops firing is how a ledger starts filing things differently.
    pub skipped_rules: Vec<String>,
}

impl Store {
    /// Proposes a category for a row with this label and counterparty, going `direction`.
    ///
    /// Rules first, then the person's own most recent row with the same counterparty or
    /// label. Nothing is written. Read under one lock, so the rules, the history and the
    /// categories they point at are one consistent picture.
    ///
    /// # Errors
    /// [`StoreError::Database`] if a query fails, or [`StoreError::UnreadableRow`].
    pub fn suggest_category(
        &self,
        label: &str,
        counterparty: Option<&str>,
        direction: Direction,
    ) -> Result<Suggestion, StoreError> {
        let connection = self.connection()?;
        let rules = live_rules(&connection)?;
        let history = transactions::all(&connection)?;
        let wanted = match direction {
            Direction::In => CategoryKind::Income,
            Direction::Out => CategoryKind::Expense,
        };
        let kinds = category_kinds(&connection)?;
        drop(connection);

        let (compiled, skipped) = RuleSet::compile_lenient(&rules);
        let index = HistoryIndex::build(&history);
        let subject = Subject {
            label,
            counterparty,
            raw_text: None,
            explicit: None,
        };
        let verdict = categorise::categorise(&subject, &compiled, &index);

        let fits = verdict
            .category_id
            .is_some_and(|id| kinds.get(&id) == Some(&wanted));
        Ok(Suggestion {
            verdict: if fits { verdict } else { Verdict::unmatched() },
            skipped_rules: skipped.iter().map(ToString::to_string).collect(),
        })
    }
}

/// Every live category's kind, by id.
fn category_kinds(
    connection: &rusqlite::Connection,
) -> Result<HashMap<CategoryId, CategoryKind>, StoreError> {
    let mut statement = connection
        .prepare("SELECT id, kind FROM categories WHERE deleted_at IS NULL")
        .map_err(|error| StoreError::database("prepare the category kinds", &error))?;
    let rows = statement
        .query_map([], |row| Ok(read_kind(row)))
        .map_err(|error| StoreError::database("list category kinds", &error))?;

    let mut kinds = HashMap::new();
    for row in rows {
        let (id, kind) =
            row.map_err(|error| StoreError::database("read a category kind", &error))??;
        kinds.insert(id, kind);
    }
    Ok(kinds)
}

/// Reads one category's id and kind.
fn read_kind(row: &rusqlite::Row<'_>) -> Result<(CategoryId, CategoryKind), StoreError> {
    let reader = Reader::new("category", row)?;
    Ok((reader.id("id")?, reader.variant("kind")?))
}

/// Every rule not deleted. Disabled ones come too: the core drops them itself, and says so
/// in one place rather than two.
fn live_rules(connection: &rusqlite::Connection) -> Result<Vec<CategoryRule>, StoreError> {
    let mut statement = connection
        .prepare(
            "SELECT * FROM category_rules
             WHERE deleted_at IS NULL
             ORDER BY priority, id",
        )
        .map_err(|error| StoreError::database("prepare the rule list", &error))?;
    let rows = statement
        .query_map([], |row| Ok(read_rule(row)))
        .map_err(|error| StoreError::database("list rules", &error))?;

    let mut rules = Vec::new();
    for row in rows {
        rules.push(row.map_err(|error| StoreError::database("read a rule", &error))??);
    }
    Ok(rules)
}

/// Reads one rule.
fn read_rule(row: &rusqlite::Row<'_>) -> Result<CategoryRule, StoreError> {
    let reader = Reader::new(ENTITY, row)?;
    Ok(CategoryRule {
        id: reader.id("id")?,
        pattern: reader.text("pattern")?,
        matched_field: reader.variant("matched_field")?,
        category_id: reader.id("category_id")?,
        priority: reader.narrowed("priority")?,
        is_regex: reader.flag("is_regex")?,
        enabled: reader.flag("enabled")?,
        origin: reader.variant("origin")?,
        pack_id: reader.optional_id("pack_id")?,
        sync: SyncMeta {
            created_at: reader.instant("created_at")?,
            updated_at: reader.instant("updated_at")?,
            deleted_at: reader.optional_instant("deleted_at")?,
            device_id: reader.id("device_id")?,
        },
    })
}
