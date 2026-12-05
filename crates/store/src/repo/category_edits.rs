//! Changing the category list: adding one, renaming one, and deleting one with somewhere
//! for what was filed under it to go.

use mt_core::enums::CategoryKind;
use mt_core::ids::CategoryId;
use mt_core::model::{Category, SyncMeta};
use uuid::Uuid;

use crate::change::Table;
use crate::error::StoreError;
use crate::open::Store;
use crate::repo::categories::read_one;
use crate::sql;

/// The table, for error messages.
const ENTITY: &str = "category";

/// What a person supplies to add a category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewCategory {
    /// What it is called. Trimmed; names need not be unique.
    pub name: String,
    /// Money in or money out.
    pub kind: CategoryKind,
    /// The category it sits inside, one level only, of the same kind.
    pub parent_id: Option<CategoryId>,
}

impl Store {
    /// Adds a category at the end of the list and returns it.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a parent that does not exist, [`StoreError::Invalid`] for
    /// a parent of the other kind, one that is itself inside another, or a name the model
    /// refuses; or [`StoreError::Database`].
    pub fn create_category(&self, new: &NewCategory) -> Result<Category, StoreError> {
        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let connection = self.connection()?;
        let parent = new
            .parent_id
            .map(|id| read_one(&connection, id))
            .transpose()?;
        if let Some(parent) = &parent {
            refuse_other_kind(parent.kind, new.kind)?;
        }
        // After every category ever made, deleted ones too, so a new one never takes a
        // position a deletion still holds.
        let sort_order: i32 = connection
            .query_row(
                "SELECT coalesce(max(sort_order) + 1, 0) FROM categories",
                [],
                |row| row.get(0),
            )
            .map_err(|error| StoreError::database("read the category order", &error))?;
        let category = Category {
            id: CategoryId::from(Uuid::now_v7()),
            name: new.name.trim().to_owned(),
            parent_id: new.parent_id,
            kind: new.kind,
            icon: None,
            is_system: false,
            sort_order,
            sync: SyncMeta {
                created_at: now,
                updated_at: now,
                deleted_at: None,
                device_id: self.device_id(),
            },
        };
        category
            .validate()
            .and_then(|()| category.validate_under(parent.as_ref()))
            .map_err(|reason| StoreError::invalid(ENTITY, &reason))?;
        let stamped = sql::millis_from_instant(ENTITY, now)?;
        connection
            .execute(
                "INSERT INTO categories (
                     id, name, parent_id, kind, icon, is_system, sort_order,
                     created_at, updated_at, deleted_at, device_id
                 ) VALUES (?1, ?2, ?3, ?4, NULL, 0, ?5, ?6, ?6, NULL, ?7)",
                rusqlite::params![
                    category.id.to_string(),
                    category.name,
                    category.parent_id.map(|id| id.to_string()),
                    category.kind.as_str(),
                    category.sort_order,
                    stamped,
                    category.sync.device_id.to_string(),
                ],
            )
            .map_err(|error| StoreError::database("insert a category", &error))?;
        drop(connection);
        self.published(&[Table::Categories])?;
        Ok(category)
    }

    /// Renames a category and returns it as it now stands. Only the name changes.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a category that does not exist, [`StoreError::Invalid`]
    /// for a name the model refuses, or [`StoreError::Database`].
    pub fn rename_category(&self, id: CategoryId, name: &str) -> Result<Category, StoreError> {
        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let connection = self.connection()?;
        let current = read_one(&connection, id)?;
        let renamed = Category {
            name: name.trim().to_owned(),
            ..current.clone()
        };
        renamed
            .validate()
            .map_err(|reason| StoreError::invalid(ENTITY, &reason))?;
        let stamped = sql::millis_from_instant(ENTITY, now.max(current.sync.updated_at))?;
        connection
            .execute(
                "UPDATE categories SET name = ?2, updated_at = max(updated_at + 1, ?3), device_id = ?4, dirty = 1
                 WHERE id = ?1 AND deleted_at IS NULL",
                rusqlite::params![
                    id.to_string(),
                    renamed.name,
                    stamped,
                    self.device_id().to_string()
                ],
            )
            .map_err(|error| StoreError::database("rename a category", &error))?;
        let written = read_one(&connection, id)?;
        drop(connection);
        self.published(&[Table::Categories])?;
        Ok(written)
    }

    /// Deletes a category, moving what was filed under it to `move_to`, or to no category.
    ///
    /// Its rows, its regular payments and its pending inbox lines move to the target; its
    /// learned rules move with them, or go when there is no target, since a rule that files
    /// under nothing files nothing. All of it in one transaction, so a failure leaves nothing
    /// half moved. A
    /// category with subcategories or a budget is refused: those are for the person to
    /// move or remove first, not for a delete to decide.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] for a category or target that does not exist,
    /// [`StoreError::Invalid`] for a target that is the category itself or of the other
    /// kind, or for a category with subcategories or a budget; or [`StoreError::Database`].
    pub fn delete_category(
        &self,
        id: CategoryId,
        move_to: Option<CategoryId>,
    ) -> Result<(), StoreError> {
        let now = sql::to_stored_precision(ENTITY, self.now())?;
        let mut connection = self.connection()?;
        let doomed = read_one(&connection, id)?;
        if let Some(target) = move_to {
            if target == id {
                return Err(invalid("it is the category being deleted"));
            }
            refuse_other_kind(read_one(&connection, target)?.kind, doomed.kind)?;
        }
        if counted(
            &connection,
            "SELECT count(*) FROM categories WHERE parent_id = ?1 AND deleted_at IS NULL",
            id,
        )? > 0
        {
            return Err(invalid("it has subcategories; move or delete those first"));
        }
        if counted(
            &connection,
            "SELECT count(*) FROM budgets WHERE category_id = ?1 AND deleted_at IS NULL",
            id,
        )? > 0
        {
            return Err(invalid("it has a budget; remove the budget first"));
        }

        let stamped = sql::millis_from_instant(ENTITY, now.max(doomed.sync.updated_at))?;
        let device = self.device_id().to_string();
        let target = move_to.map(|target| target.to_string());
        let transaction = connection
            .transaction()
            .map_err(|error| StoreError::database("begin deleting a category", &error))?;
        // Every statement takes the category, the target (or none), the stamp and the device.
        let moving = |sql: &str, operation: &'static str| {
            transaction
                .execute(
                    sql,
                    rusqlite::params![id.to_string(), target, stamped, device],
                )
                .map(|_| ())
                .map_err(|error| StoreError::database(operation, &error))
        };
        // These take the category, the stamp and the device: there is no target to name.
        let ending = |sql: &str, operation: &'static str| {
            transaction
                .execute(sql, rusqlite::params![id.to_string(), stamped, device])
                .map(|_| ())
                .map_err(|error| StoreError::database(operation, &error))
        };
        // `max(updated_at + 1, ?3)` stamps each row strictly after its own last write, even if
        // the clock was stepped back: the sync must never read two writes as one.
        moving(
            "UPDATE transactions SET category_id = ?2, updated_at = max(updated_at + 1, ?3), device_id = ?4, dirty = 1
             WHERE category_id = ?1 AND deleted_at IS NULL",
            "move a deleted category's rows",
        )?;
        moving(
            "UPDATE recurring SET category_id = ?2, updated_at = max(updated_at + 1, ?3), device_id = ?4, dirty = 1
             WHERE category_id = ?1 AND deleted_at IS NULL",
            "move a deleted category's regular payments",
        )?;
        if move_to.is_some() {
            moving(
                "UPDATE category_rules SET category_id = ?2, updated_at = max(updated_at + 1, ?3), device_id = ?4, dirty = 1
                 WHERE category_id = ?1 AND deleted_at IS NULL",
                "move a deleted category's rules",
            )?;
        } else {
            ending(
                "UPDATE category_rules SET deleted_at = max(created_at, ?2), updated_at = max(updated_at + 1, ?2),
                     device_id = ?3, dirty = 1
                 WHERE category_id = ?1 AND deleted_at IS NULL",
                "remove a deleted category's rules",
            )?;
        }
        // The inbox never syncs, so it carries no `dirty` flag to raise.
        moving(
            "UPDATE inbox_items SET category_id = ?2, updated_at = max(updated_at, ?3), device_id = ?4
             WHERE category_id = ?1 AND status = 'pending' AND deleted_at IS NULL",
            "move a deleted category's inbox lines",
        )?;
        ending(
            "UPDATE categories SET deleted_at = ?2, updated_at = max(updated_at + 1, ?2), device_id = ?3, dirty = 1
             WHERE id = ?1 AND deleted_at IS NULL",
            "delete a category",
        )?;
        transaction
            .commit()
            .map_err(|error| StoreError::database("commit deleting a category", &error))?;
        drop(connection);
        self.published(&[
            Table::Categories,
            Table::Transactions,
            Table::Recurring,
            Table::CategoryRules,
            Table::InboxItems,
        ])
    }
}

fn invalid(reason: &str) -> StoreError {
    StoreError::Invalid {
        entity: ENTITY,
        reason: reason.to_owned(),
    }
}

/// Refuses a category of the other kind, saying which kind each one is.
fn refuse_other_kind(found: CategoryKind, wanted: CategoryKind) -> Result<(), StoreError> {
    if found == wanted {
        return Ok(());
    }
    Err(invalid(&format!(
        "it is an {} category and this one is {}",
        found.as_str(),
        wanted.as_str()
    )))
}

/// How many rows a counting query finds for one category.
fn counted(
    connection: &rusqlite::Connection,
    sql: &str,
    id: CategoryId,
) -> Result<i64, StoreError> {
    connection
        .query_row(sql, [id.to_string()], |row| row.get(0))
        .map_err(|error| StoreError::database("count what a category holds", &error))
}
