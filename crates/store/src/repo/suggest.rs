//! The category to propose for a row someone is typing: `mt-core`'s ladder, run over this
//! device's own rules and history.
//!
//! The ladder is the core's; what is here is reading its inputs and one rule of the
//! store's own: only a live category of the kind the direction wants can be proposed.
//!
//! That rule narrows what the ladder is given, not what it answers. Kofi can be both
//! someone money goes to and someone it comes from; if the ladder saw every Kofi row, the
//! most recent — an expense — would be its answer for money in too, and dropping that answer
//! afterwards would hide the income filing one step further down. So rules and history
//! that point at a deleted category, or one of the other kind, never reach the ladder, and
//! history is limited to rows that went the same way.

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
        let wanted = direction.category_kind();
        let kinds = category_kinds(&connection)?;
        drop(connection);

        // A broken rule is reported whichever way this row goes and whatever it points at:
        // the notice says a stored rule has stopped working, which is true of the ledger,
        // not of this question. So the skipped list comes from every rule.
        let (_, skipped) = RuleSet::compile_lenient(&rules);

        let fits = |id: &CategoryId| kinds.get(id) == Some(&wanted);
        let rules: Vec<CategoryRule> = rules
            .into_iter()
            .filter(|rule| fits(&rule.category_id))
            .collect();
        let history = history
            .iter()
            .filter(|row| row.direction == direction && row.category_id.as_ref().is_some_and(fits));

        let (compiled, _) = RuleSet::compile_lenient(&rules);
        let index = HistoryIndex::build(history);
        let subject = Subject {
            label,
            counterparty,
            raw_text: None,
            explicit: None,
        };
        let verdict = categorise::categorise(&subject, &compiled, &index);

        // Both inputs are already narrowed, so this only holds the line if the ladder ever
        // grows a step that proposes a category from somewhere else.
        let verdict = if verdict.category_id.as_ref().is_some_and(fits) {
            verdict
        } else {
            Verdict::unmatched()
        };
        Ok(Suggestion {
            verdict,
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
