//! Categories: what a row was for.

use std::collections::HashMap;

use mt_core::enums::{CategoryKind, Direction};
use mt_core::ids::{CategoryId, NO_DEVICE};
use mt_core::model::{Category, SyncMeta};
use mt_core::starters;

use crate::change::Table;
use crate::error::StoreError;
use crate::open::Store;
use crate::sql::{self, Reader};

/// The table, for error messages.
const ENTITY: &str = "category";

impl Store {
    /// Gives a new ledger its starting categories, all at once or not at all.
    ///
    /// Does nothing if the ledger has ever had a category — deleted ones included, so a
    /// person who cleared the list out does not find it refilled on the next open. Returns
    /// whether it wrote anything.
    ///
    /// Each starter is written as every device writes it: its id from its key, stamped
    /// [`starters::SEEDED_AT`] by no device, and not waiting to be sent. Two devices that
    /// join one ledger already hold the same set, and only a starter someone has changed
    /// travels.
    ///
    /// # Errors
    /// [`StoreError::Invalid`] if a starter is refused by the model, or
    /// [`StoreError::Database`] if the inserts fail; none of them is kept if one does.
    pub fn seed_categories(&self) -> Result<bool, StoreError> {
        let stamped = sql::millis_from_instant(ENTITY, starters::SEEDED_AT)?;
        {
            let mut connection = self.connection()?;
            // Counted and written in one transaction under the lock, so two opens racing on
            // a fresh ledger cannot both find it empty and seed it twice.
            let transaction = connection
                .transaction()
                .map_err(|error| StoreError::database("begin seeding categories", &error))?;
            let existing: i64 = transaction
                .query_row("SELECT count(*) FROM categories", [], |row| row.get(0))
                .map_err(|error| StoreError::database("count categories", &error))?;
            if existing > 0 {
                return Ok(false);
            }

            for (order, starter) in starters::CATEGORIES.iter().enumerate() {
                let category = Category {
                    id: starters::starter_id(starter.key),
                    name: starter.name.to_owned(),
                    parent_id: None,
                    kind: starter.kind,
                    icon: None,
                    is_system: false,
                    sort_order: i32::try_from(order).map_err(|_| StoreError::Invalid {
                        entity: ENTITY,
                        reason: "more starters than a sort order can number".to_owned(),
                    })?,
                    sync: SyncMeta {
                        created_at: starters::SEEDED_AT,
                        updated_at: starters::SEEDED_AT,
                        deleted_at: None,
                        device_id: NO_DEVICE,
                    },
                };
                category
                    .validate()
                    .map_err(|reason| StoreError::invalid(ENTITY, &reason))?;
                transaction
                    .execute(
                        "INSERT INTO categories (
                             id, name, parent_id, kind, icon, is_system, sort_order,
                             created_at, updated_at, deleted_at, device_id, dirty
                         ) VALUES (?1, ?2, NULL, ?3, NULL, 0, ?4, ?5, ?5, NULL, ?6, 0)",
                        rusqlite::params![
                            category.id.to_string(),
                            category.name,
                            category.kind.as_str(),
                            category.sort_order,
                            stamped,
                            category.sync.device_id.to_string(),
                        ],
                    )
                    .map_err(|error| StoreError::database("insert a starting category", &error))?;
            }

            transaction
                .commit()
                .map_err(|error| StoreError::database("commit the starting categories", &error))?;
        }
        self.published(&[Table::Categories])?;
        Ok(true)
    }

    /// Every category that has not been deleted, in display order.
    ///
    /// # Errors
    /// [`StoreError::Database`] if the query fails, or [`StoreError::UnreadableRow`] for a
    /// row that will not read back.
    pub fn categories(&self) -> Result<Vec<Category>, StoreError> {
        all(&*self.connection()?)
    }
}

/// One live category, or [`StoreError::NotFound`], on a connection the caller holds.
pub(crate) fn read_one(
    connection: &rusqlite::Connection,
    id: CategoryId,
) -> Result<Category, StoreError> {
    let found = connection.query_row(
        "SELECT * FROM categories WHERE id = ?1 AND deleted_at IS NULL",
        [id.to_string()],
        |row| Ok(read(row)),
    );
    match found {
        Ok(category) => category,
        Err(rusqlite::Error::QueryReturnedNoRows) => Err(StoreError::NotFound {
            entity: ENTITY,
            id: id.to_string(),
        }),
        Err(error) => Err(StoreError::database("read a category", &error)),
    }
}

/// Every live category in display order, on a connection the caller already holds.
pub(crate) fn all(connection: &rusqlite::Connection) -> Result<Vec<Category>, StoreError> {
    let mut statement = connection
        .prepare(
            "SELECT * FROM categories
             WHERE deleted_at IS NULL
             ORDER BY sort_order, id",
        )
        .map_err(|error| StoreError::database("prepare the category list", &error))?;
    let rows = statement
        .query_map([], |row| Ok(read(row)))
        .map_err(|error| StoreError::database("list categories", &error))?;

    let mut categories = Vec::new();
    for row in rows {
        categories.push(row.map_err(|error| StoreError::database("read a category", &error))??);
    }
    Ok(categories)
}

/// Fails unless the category exists, has not been deleted, and is of the kind a row going
/// `direction` is filed under — on a connection the caller already holds, so the check and
/// the write that depends on it share one lock.
///
/// The kind is the store's to enforce, not only the screens': money in filed under "Rent &
/// housing" would count as spending in every breakdown, whichever caller wrote it.
pub(crate) fn require(
    connection: &rusqlite::Connection,
    id: CategoryId,
    direction: Direction,
) -> Result<(), StoreError> {
    let (name, kind) = name_and_kind(connection, id)?;
    require_kind(&name, kind, direction)
}

/// As [`require`], against categories already read with [`names_and_kinds`].
pub(crate) fn require_among(
    found: &HashMap<CategoryId, (String, CategoryKind)>,
    id: CategoryId,
    direction: Direction,
) -> Result<(), StoreError> {
    let (name, kind) = found.get(&id).ok_or_else(|| StoreError::NotFound {
        entity: ENTITY,
        id: id.to_string(),
    })?;
    require_kind(name, *kind, direction)
}

fn require_kind(name: &str, kind: CategoryKind, direction: Direction) -> Result<(), StoreError> {
    if kind != direction.category_kind() {
        return Err(StoreError::Invalid {
            entity: ENTITY,
            reason: format!(
                "“{name}” is for money {}, and this row is money {direction}",
                way_of(kind)
            ),
        });
    }
    Ok(())
}

/// The live categories among `ids`, each with its name and kind, in one query; an id not in
/// the answer is a category that does not exist or was deleted.
pub(crate) fn names_and_kinds(
    connection: &rusqlite::Connection,
    ids: &[CategoryId],
) -> Result<HashMap<CategoryId, (String, CategoryKind)>, StoreError> {
    let wanted: Vec<String> = ids.iter().map(ToString::to_string).collect();
    let wanted = serde_json::to_string(&wanted).map_err(|error| StoreError::Invalid {
        entity: ENTITY,
        reason: error.to_string(),
    })?;
    let mut statement = connection
        .prepare(
            "SELECT id, name, kind FROM categories
             WHERE deleted_at IS NULL AND id IN (SELECT value FROM json_each(?1))",
        )
        .map_err(|error| StoreError::database("prepare to read categories", &error))?;
    let rows = statement
        .query_map([wanted], |row| {
            Ok(Reader::new(ENTITY, row).and_then(|reader| {
                Ok((
                    reader.id::<CategoryId>("id")?,
                    (reader.text("name")?, reader.variant("kind")?),
                ))
            }))
        })
        .map_err(|error| StoreError::database("read categories", &error))?;
    let mut found = HashMap::with_capacity(ids.len());
    for row in rows {
        let (id, named) =
            row.map_err(|error| StoreError::database("read a category", &error))??;
        found.insert(id, named);
    }
    Ok(found)
}

/// A live category's name and kind, or [`StoreError::NotFound`], on a connection the caller
/// already holds.
pub(crate) fn name_and_kind(
    connection: &rusqlite::Connection,
    id: CategoryId,
) -> Result<(String, CategoryKind), StoreError> {
    let found = connection.query_row(
        "SELECT id, name, kind FROM categories WHERE id = ?1 AND deleted_at IS NULL",
        [id.to_string()],
        |row| Ok(read_name_and_kind(row)),
    );
    match found {
        Ok(read) => read,
        Err(rusqlite::Error::QueryReturnedNoRows) => Err(StoreError::NotFound {
            entity: ENTITY,
            id: id.to_string(),
        }),
        Err(error) => Err(StoreError::database("read a category", &error)),
    }
}

/// Reads the two columns [`name_and_kind`] needs.
fn read_name_and_kind(row: &rusqlite::Row<'_>) -> Result<(String, CategoryKind), StoreError> {
    let reader = Reader::new(ENTITY, row)?;
    Ok((reader.text("name")?, reader.variant("kind")?))
}

/// Which way a kind of category's money goes, in the words a refusal uses.
const fn way_of(kind: CategoryKind) -> &'static str {
    match kind {
        CategoryKind::Income => "in",
        CategoryKind::Expense => "out",
    }
}

/// Reads one row.
pub(crate) fn read(row: &rusqlite::Row<'_>) -> Result<Category, StoreError> {
    let reader = Reader::new(ENTITY, row)?;
    Ok(Category {
        id: reader.id("id")?,
        name: reader.text("name")?,
        parent_id: reader.optional_id("parent_id")?,
        kind: reader.variant("kind")?,
        icon: reader.optional_text("icon")?,
        is_system: reader.flag("is_system")?,
        sort_order: reader.narrowed("sort_order")?,
        sync: SyncMeta {
            created_at: reader.instant("created_at")?,
            updated_at: reader.instant("updated_at")?,
            deleted_at: reader.optional_instant("deleted_at")?,
            device_id: reader.id("device_id")?,
        },
    })
}
