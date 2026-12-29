//! The tables of the view (RFC 0006, "Where the view lives") and the
//! version in `meta` that says whether they match the code and the model.
//! The layout is internal to the core and not a stable format (the same
//! section); only the `log` table follows RFC 0002, "The log on disk".
//! `confirmed_accounts` is no part of the view: it holds what a person
//! confirmed, which no fold computes (`super::accounts`). The `log`'s
//! `written_at` came later (NOC-231): a database from before gains it on
//! open, `NULL` in every row, and keeps its format version. Nor is
//! `shreds_held`: when this device first held each shred
//! (`super::shreds_held`), nor `ad_hoc_copies`: which object each copy in
//! an ad-hoc space came from (`super::ad_hoc`), nor `pending_moves`: the
//! moves whose second change this device has still to write
//! (`super::pending_moves`), nor `person_key_records`: the person-key
//! records whose keys this device holds (`super::person_key_records`),
//! nor `stored_files`: the stored files this device holds
//! (`super::stored_files`), nor `pairing_challenges` and `pairing_spaces`:
//! the pairing requests this device challenged and the spaces chosen for
//! an agent it answered (`super::pairing_challenges`,
//! `super::pairing_spaces`).

use crate::plugins::Registry;
use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};

pub(super) use super::migrate::Additions;
use super::model::{Direction, Field, Index, Model, Scope};
use super::{Error, stored_lock, through};
use crate::basic::Kind;
use crate::model_lock::ModelLock;
use crate::texts;

/// The tables every view has, whatever its model.
pub(super) const FIXED: &str = "
CREATE TABLE IF NOT EXISTS log (
    local_position INTEGER PRIMARY KEY,
    space_id BLOB NOT NULL,
    change_id BLOB NOT NULL,
    relay_position INTEGER,
    relay_refusal TEXT,
    state TEXT NOT NULL,
    reason TEXT,
    frame BLOB NOT NULL,
    written_at INTEGER,
    UNIQUE (space_id, change_id)
) STRICT;
CREATE TABLE IF NOT EXISTS parked (
    space_id BLOB NOT NULL,
    change_id BLOB NOT NULL,
    position INTEGER NOT NULL,
    reason TEXT NOT NULL,
    PRIMARY KEY (space_id, change_id, position)
) STRICT;
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS confirmed_accounts (
    account_key BLOB PRIMARY KEY NOT NULL,
    confirmed_at INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS pending_links (
    statement BLOB PRIMARY KEY NOT NULL,
    change_id BLOB
) STRICT;
CREATE TABLE IF NOT EXISTS joined (
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1)
) STRICT;
CREATE TABLE IF NOT EXISTS origin (
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    origin TEXT NOT NULL CHECK (origin IN ('created', 'paired', 'recovered'))
) STRICT;
CREATE TABLE IF NOT EXISTS ad_hoc_copies (
    space_id BLOB NOT NULL,
    copy_id BLOB NOT NULL,
    source_space_id BLOB NOT NULL,
    source_id BLOB NOT NULL,
    PRIMARY KEY (space_id, copy_id),
    UNIQUE (space_id, source_space_id, source_id)
) STRICT;
CREATE TABLE IF NOT EXISTS pending_moves (
    old_space_id BLOB NOT NULL,
    object_id BLOB NOT NULL,
    new_space_id BLOB NOT NULL,
    collection TEXT NOT NULL,
    PRIMARY KEY (old_space_id, object_id)
) STRICT;
CREATE TABLE IF NOT EXISTS shreds_held (
    space_id BLOB NOT NULL,
    change_id BLOB NOT NULL,
    held_at INTEGER NOT NULL,
    PRIMARY KEY (space_id, change_id)
) STRICT;
CREATE TABLE IF NOT EXISTS person_key_records (
    space_id BLOB NOT NULL,
    person_key_id BLOB NOT NULL,
    generation INTEGER NOT NULL,
    writer BLOB NOT NULL,
    wrapped BLOB NOT NULL,
    signature BLOB NOT NULL,
    waiting INTEGER NOT NULL,
    PRIMARY KEY (space_id, person_key_id, generation, writer)
) STRICT;
CREATE TABLE IF NOT EXISTS pairing_challenges (
    request_id BLOB PRIMARY KEY,
    sealed BLOB NOT NULL,
    invitation BLOB NOT NULL,
    posted_at INTEGER NOT NULL,
    until INTEGER NOT NULL,
    first INTEGER NOT NULL,
    second INTEGER NOT NULL,
    wrong_answers INTEGER NOT NULL DEFAULT 0,
    answered_at INTEGER
) STRICT;
CREATE TABLE IF NOT EXISTS pairing_spaces (
    request_id BLOB NOT NULL,
    position INTEGER NOT NULL,
    space_id BLOB NOT NULL,
    role INTEGER NOT NULL,
    PRIMARY KEY (request_id, position)
) STRICT;
CREATE TABLE IF NOT EXISTS stored_files (
    space_id BLOB NOT NULL,
    file_id BLOB NOT NULL,
    sealed_size INTEGER NOT NULL,
    committed INTEGER NOT NULL DEFAULT 0,
    last_opened INTEGER,
    unset INTEGER NOT NULL DEFAULT 0,
    reference BLOB,
    added_at INTEGER,
    PRIMARY KEY (space_id, file_id)
) STRICT;
CREATE TABLE IF NOT EXISTS file_references (
    space_id BLOB NOT NULL,
    collection TEXT NOT NULL,
    object_id BLOB NOT NULL,
    field TEXT NOT NULL,
    file_id BLOB NOT NULL,
    author BLOB NOT NULL,
    folded INTEGER NOT NULL,
    live INTEGER NOT NULL,
    PRIMARY KEY (space_id, collection, object_id, field, file_id)
) STRICT;
CREATE INDEX IF NOT EXISTS file_references_file ON file_references (space_id, file_id, live, folded);
CREATE TABLE IF NOT EXISTS objects (
    space_id BLOB NOT NULL,
    object_id BLOB NOT NULL,
    state BLOB NOT NULL,
    PRIMARY KEY (space_id, object_id)
) STRICT;
";

/// Adds `written_at` to the `log` of a database from before it (NOC-231):
/// additive, so its rows read `NULL` and a core that does not know the
/// column ignores it.
fn add_written_at(conn: &Connection) -> Result<(), Error> {
    let has: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('log') WHERE name = 'written_at')",
        [],
        |row| row.get(0),
    )?;
    if !has {
        conn.execute_batch("ALTER TABLE log ADD COLUMN written_at INTEGER;")?;
    }
    Ok(())
}

/// Adds `unset` to the `stored_files` of a database from before it
/// (NOC-853): additive, so its rows read 0, every file it holds came from
/// the relay or a write set it, and a core that does not know the column
/// ignores it.
fn add_unset(conn: &Connection) -> Result<(), Error> {
    let has: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('stored_files') WHERE name = 'unset')",
        [],
        |row| row.get(0),
    )?;
    if !has {
        conn.execute_batch(
            "ALTER TABLE stored_files ADD COLUMN unset INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

/// Adds `reference` and `added_at` to the `stored_files` of a database
/// from before them (NOC-1075): additive, so its rows read `NULL`, an unset
/// file of it has no reference to find and counts as old, and a core that
/// does not know the columns ignores them. It also clears both from every
/// set file, which an older core may have left behind.
fn add_unset_reference(conn: &Connection) -> Result<(), Error> {
    for (column, kind) in [("reference", "BLOB"), ("added_at", "INTEGER")] {
        let has: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info('stored_files') WHERE name = ?1)",
            [column],
            |row| row.get(0),
        )?;
        if !has {
            conn.execute_batch(&format!(
                "ALTER TABLE stored_files ADD COLUMN {column} {kind};"
            ))?;
        }
    }
    // An older core sets a file without knowing the columns, and leaves
    // the reference with its key behind: a set file keeps none (NOC-1075).
    conn.execute_batch(
        "UPDATE stored_files SET reference = NULL, added_at = NULL
         WHERE unset = 0 AND (reference IS NOT NULL OR added_at IS NOT NULL);",
    )?;
    Ok(())
}

/// An SQL identifier, quoted, so that any collection or field name is one.
pub(super) fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The table of a collection's read values.
pub(super) fn rows(collection: &str) -> String {
    rows_in("", collection)
}

/// The table of a collection's merge states.
pub(super) fn states(collection: &str) -> String {
    states_in("", collection)
}

/// The prefix of the tables a full rebuild folds into, beside the view's
/// own, until it swaps them in (RFC 0006, "How"; NOC-227).
pub(super) const STAGING: &str = "r_";

/// The table of a collection's read values, under `prefix`: empty for the
/// view's own tables, [`STAGING`] for a rebuild's.
pub(super) fn rows_in(prefix: &str, collection: &str) -> String {
    quote(&format!("{prefix}c_{collection}"))
}

/// The table of a collection's merge states, under `prefix`.
pub(super) fn states_in(prefix: &str, collection: &str) -> String {
    quote(&format!("{prefix}fs_{collection}"))
}

/// The table of the objects' creates and deletes, under `prefix`.
pub(super) fn objects_in(prefix: &str) -> String {
    quote(&format!("{prefix}objects"))
}

/// The column of a field's read value.
pub(super) fn column(field: &str) -> String {
    quote(&format!("f_{field}"))
}

/// The SQLite index of a declared index, qualified by its collection,
/// since index names are scoped per collection. A name of the lock has no
/// `_` (RFC 0005), so no two declared indexes share an SQLite index.
pub(super) fn index_name(index: &Index) -> String {
    format!("ix_{}_{}", index.collection, index.name)
}

/// The columns of a declared index's SQLite index, in order, each with
/// its direction (RFC 0006, "Declared indexes"). Every index ends with the
/// object id, so its order is total: one that spans every space orders by
/// its keys, then the space id; one that runs in one space puts the space
/// id first (RFC 0006, "Declared indexes").
pub(super) fn index_columns(index: &Index) -> Vec<(String, Direction)> {
    let ascending = |name: &str| (name.to_owned(), Direction::Ascending);
    let keys = index
        .keys
        .iter()
        .map(|(key, direction)| (key_column(key), *direction));
    match index.scope {
        Scope::Member => keys
            .chain([ascending("space_id"), ascending("object_id")])
            .collect(),
        Scope::Space => std::iter::once(ascending("space_id"))
            .chain(keys)
            .chain([ascending("object_id")])
            .collect(),
    }
}

/// The column of an index key: the field's own, or for a through key
/// `reference.field` the column the view keeps its target's value in.
pub(super) fn key_column(key: &str) -> String {
    match through::split(key) {
        Some(_) => through::through_column(key),
        None => column(key),
    }
}

/// How many leading columns of an index's SQLite index a lookup fixes with
/// equality: the space id when the index runs in one space, then the
/// declared equality prefix.
pub(super) fn prefix(index: &Index) -> usize {
    index.equality + usize::from(index.scope == Scope::Space)
}

/// The SQLite type a field's column holds (RFC 0006: `INTEGER`, `REAL`,
/// `TEXT` or `BLOB`).
pub(super) fn column_type(field: &Field) -> &'static str {
    match field {
        Field::Basic(t) => match t.kind {
            Kind::Text | Kind::Choice(_) => "TEXT",
            Kind::Integer | Kind::Boolean | Kind::Date | Kind::Timestamp => "INTEGER",
            Kind::Float => "REAL",
            // An inline file's and a stored file's column stays NULL: no
            // index uses it, and the value is read from the merge state.
            Kind::InlineFile | Kind::StoredFile => "BLOB",
        },
        _ => "BLOB",
    }
}

/// Whether the view's tables match the model the view is opened with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Fit {
    /// They do: new tables, or tables folded by this model.
    Current,
    /// They were folded by the model of the stored lock, and the model
    /// they are opened with only adds to it: the view is migrated in place
    /// (RFC 0006, "Rebuilding the view"; `super::migrate`).
    Migrate(Additions),
    /// They were folded by another model, which the lock check accepted:
    /// the log must be folded again (RFC 0006, "Rebuilding the view").
    /// Holds that model when it is known, the stored lock's, so that the
    /// old tables can serve while a rebuild runs (`super::rebuild`).
    Refold(Option<Box<Model>>),
}

/// A value of `meta`, when it holds one.
pub(super) fn meta(conn: &Connection, key: &str) -> Result<Option<String>, Error> {
    let value = conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?;
    Ok(value)
}

/// Opens the view's tables on `conn`: creates them in a new database, and
/// otherwise checks that `meta` names this format, and `lock` against the
/// lock the database was last opened with (`super::stored_lock`). Says
/// whether the tables were folded by `model`.
pub(super) fn open(
    conn: &Connection,
    model: &Model,
    lock: &ModelLock,
    registry: &Registry,
) -> Result<Fit, Error> {
    conn.execute_batch(FIXED)?;
    add_written_at(conn)?;
    add_unset(conn)?;
    add_unset_reference(conn)?;
    let hash = hex(&model.hash());
    match meta(conn, "format")? {
        None => {
            conn.execute(
                "INSERT INTO meta (key, value) VALUES ('format', ?1), ('model', ?2)",
                params![super::View::FORMAT.to_string(), hash],
            )?;
            stored_lock::store(conn, lock)?;
            create(conn, model)?;
            Ok(Fit::Current)
        }
        Some(format) => {
            let found = format
                .parse()
                .map_err(|_| Error::Corrupt(texts::UNREADABLE_META_FORMAT))?;
            if found != super::View::FORMAT {
                return Err(Error::Format { found });
            }
            let folded_by = meta(conn, "model")?;
            let current = folded_by.as_deref() == Some(hash.as_str());
            // The lock the tables may have been folded by, read before the
            // check stores the new one in its place.
            let stored = meta(conn, "lock")?;
            stored_lock::check(conn, lock, current)?;
            if current {
                return Ok(Fit::Current);
            }
            // The model the tables were folded by: the stored lock's, with
            // the plugins of this open or with none, so that a plugin
            // registered now finds the fields it adds (RFC 0011, "A type
            // that is not registered"; NOC-84). Each also as a core before
            // the stored file's field read it, with that field unregistered,
            // so that its column is added and the sets parked on it fold,
            // as a plugin's do (RFC 0022, "How a field refers to a stored
            // file"; NOC-953).
            let stored = stored.and_then(|text| ModelLock::from_json(&text).ok());
            let old = [registry, &Registry::default()]
                .into_iter()
                .filter_map(|registry| Model::from_lock_with(stored.as_ref()?, registry).ok())
                .flat_map(|old| {
                    let before = without_stored_files(&old, stored.as_ref());
                    [Some(old), before].into_iter().flatten()
                })
                .find(|old| folded_by.as_deref() == Some(hex(&old.hash()).as_str()));
            Ok(match old {
                Some(old) => match Additions::between(&old, model) {
                    Some(additions) => Fit::Migrate(additions),
                    None => Fit::Refold(Some(Box::new(old))),
                },
                None => Fit::Refold(None),
            })
        }
    }
}

/// `model` as a core before NOC-953 read `lock`: each stored file's field,
/// `ncdb/file` without `inline`, unregistered and without a column. None
/// when `model` has no such field.
fn without_stored_files(model: &Model, lock: Option<&ModelLock>) -> Option<Model> {
    let lock = lock?;
    let mut before = model.clone();
    let mut changed = false;
    for (name, collection) in &lock.collections {
        for (field, f) in &collection.fields {
            if !matches!(f.kind, crate::model_lock::Kind::File { inline: false }) {
                continue;
            }
            if let Some(fields) = before.collections.get_mut(name)
                && fields.remove(field).is_some()
            {
                before
                    .unregistered
                    .entry(name.clone())
                    .or_default()
                    .insert(field.clone(), (f.kind.type_id().to_owned(), f.rule));
                changed = true;
            }
        }
    }
    changed.then_some(before)
}

/// Drops the tables of every collection, with their indexes, and the
/// objects' states, and creates the tables of `model` in their place,
/// empty: the start of folding the log again. `meta` then names `model`.
pub(super) fn replace(conn: &Connection, model: &Model) -> Result<(), Error> {
    drop_collections(conn)?;
    conn.execute("DELETE FROM objects", [])?;
    create(conn, model)?;
    conn.execute(
        "UPDATE meta SET value = ?1 WHERE key = 'model'",
        [hex(&model.hash())],
    )?;
    Ok(())
}

/// Drops the tables of every collection, with their indexes.
fn drop_collections(conn: &Connection) -> Result<(), Error> {
    let tables: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'table'
             AND (name LIKE 'c\\_%' ESCAPE '\\' OR name LIKE 'fs\\_%' ESCAPE '\\')",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for table in tables {
        conn.execute_batch(&format!("DROP TABLE {};", quote(&table)))?;
    }
    Ok(())
}

/// Creates the tables of every collection and the SQLite index of every
/// declared index. A collection's table holds, beside the columns of its
/// fields, whether the object is deleted, so that its indexes leave the
/// deleted objects out while a read by id still finds them.
fn create(conn: &Connection, model: &Model) -> Result<(), Error> {
    for (collection, fields) in &model.collections {
        create_collection(conn, collection, fields)?;
    }
    for index in &model.indexes {
        create_index(conn, model, index)?;
    }
    Ok(())
}

/// Creates the tables of one collection: its read values, with a column
/// for each field that has one, and its merge states.
pub(super) fn create_collection(
    conn: &Connection,
    collection: &str,
    fields: &BTreeMap<String, Field>,
) -> Result<(), Error> {
    create_collection_in(conn, "", collection, fields)
}

/// [`create_collection`], under `prefix`.
pub(super) fn create_collection_in(
    conn: &Connection,
    prefix: &str,
    collection: &str,
    fields: &BTreeMap<String, Field>,
) -> Result<(), Error> {
    let columns: String = fields
        .iter()
        .filter(|(_, field)| field.has_column())
        .map(|(name, field)| format!(", {} {}", column(name), column_type(field)))
        .collect();
    conn.execute_batch(&format!(
        "CREATE TABLE {} (
                space_id BLOB NOT NULL,
                object_id BLOB NOT NULL,
                deleted INTEGER NOT NULL DEFAULT 0{columns},
                PRIMARY KEY (space_id, object_id)
            ) STRICT;
            CREATE TABLE {} (
                space_id BLOB NOT NULL,
                object_id BLOB NOT NULL,
                field TEXT NOT NULL,
                state BLOB NOT NULL,
                PRIMARY KEY (space_id, object_id, field)
            ) STRICT;",
        rows_in(prefix, collection),
        states_in(prefix, collection),
    ))?;
    Ok(())
}

/// Drops the staging tables a rebuild cut off by a close left behind.
pub(super) fn drop_staging(conn: &Connection) -> Result<(), Error> {
    let tables: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'table'
             AND name LIKE 'r\\_%' ESCAPE '\\'",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for table in tables {
        conn.execute_batch(&format!("DROP TABLE {};", quote(&table)))?;
    }
    Ok(())
}

/// Creates a rebuild's staging tables for `model`, empty and without
/// indexes, which the swap creates once the tables hold everything.
pub(super) fn create_staging(conn: &Connection, model: &Model) -> Result<(), Error> {
    for (collection, fields) in &model.collections {
        create_collection_in(conn, STAGING, collection, fields)?;
    }
    conn.execute_batch(&format!(
        "CREATE TABLE {} (
            space_id BLOB NOT NULL,
            object_id BLOB NOT NULL,
            state BLOB NOT NULL,
            PRIMARY KEY (space_id, object_id)
        ) STRICT;",
        objects_in(STAGING)
    ))?;
    Ok(())
}

/// Swaps a rebuild's staging tables in: drops the view's collection tables
/// and objects, renames the staging tables in their place, creates the
/// indexes of `model` and names it in `meta`.
pub(super) fn swap_staging(conn: &Connection, model: &Model) -> Result<(), Error> {
    drop_collections(conn)?;
    conn.execute_batch("DROP TABLE objects;")?;
    for collection in model.collections.keys() {
        conn.execute_batch(&format!(
            "ALTER TABLE {} RENAME TO {};
             ALTER TABLE {} RENAME TO {};",
            rows_in(STAGING, collection),
            rows(collection),
            states_in(STAGING, collection),
            states(collection),
        ))?;
    }
    conn.execute_batch(&format!(
        "ALTER TABLE {} RENAME TO objects;",
        objects_in(STAGING)
    ))?;
    for index in &model.indexes {
        create_index(conn, model, index)?;
    }
    conn.execute(
        "UPDATE meta SET value = ?1 WHERE key = 'model'",
        [hex(&model.hash())],
    )?;
    Ok(())
}

/// Adds the column of a new field to its collection's table, when the
/// field has one; existing rows read it as `NULL` until an operation on
/// it is folded.
pub(super) fn add_column(
    conn: &Connection,
    collection: &str,
    name: &str,
    field: &Field,
) -> Result<(), Error> {
    if field.has_column() {
        conn.execute_batch(&format!(
            "ALTER TABLE {} ADD COLUMN {} {};",
            rows(collection),
            column(name),
            column_type(field),
        ))?;
    }
    Ok(())
}

/// Creates the SQLite index of a declared index, with the columns an
/// index through a reference reads and the index that finds the rows that
/// name a target (`super::through`), when the table lacks them.
pub(super) fn create_index(conn: &Connection, model: &Model, index: &Index) -> Result<(), Error> {
    add_through_columns(conn, model, index)?;
    let keys: Vec<String> = index_columns(index)
        .into_iter()
        .map(|(name, direction)| match direction {
            Direction::Ascending => format!("{name} ASC"),
            Direction::Descending => format!("{name} DESC"),
        })
        .collect();
    // A partial index: no declared index holds a deleted object
    // (RFC 0006, "Declared indexes"), nor one whose target does not
    // resolve (RFC 0018, "Which rows it holds"), and a lookup names the
    // same condition.
    conn.execute_batch(&format!(
        "CREATE INDEX {} ON {} ({}) WHERE {};",
        quote(&index_name(index)),
        rows(&index.collection),
        keys.join(", "),
        through::condition(index),
    ))?;
    Ok(())
}

/// Whether `collection`'s table has the column `name`, unquoted.
fn has_column(conn: &Connection, collection: &str, name: &str) -> Result<bool, Error> {
    let table = format!("c_{collection}");
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        params![table, name],
        |row| row.get(0),
    )?)
}

/// Adds to the table of an index's collection, when it lacks them, the
/// column of where each reference the index reads through resolves, the
/// column of each through key, and an index on each such reference that
/// finds the rows naming a target: an edge's end index serves, or another
/// declared index that starts with the reference across every space.
fn add_through_columns(conn: &Connection, model: &Model, index: &Index) -> Result<(), Error> {
    let table = rows(&index.collection);
    for reference in through::references(index) {
        if !has_column(conn, &index.collection, &format!("t_{reference}"))? {
            conn.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {} BLOB;",
                through::target_column(reference)
            ))?;
        }
        let served = model.indexes.iter().any(|other| {
            other.collection == index.collection
                && other.scope == Scope::Member
                && other.keys.first().is_some_and(|(key, _)| key == reference)
        });
        if !served {
            let link = matches!(
                model.field(&index.collection, reference),
                Some(Field::Link(_))
            );
            let keys = if link {
                format!("{}, space_id", column(reference))
            } else {
                column(reference)
            };
            conn.execute_batch(&format!(
                "CREATE INDEX IF NOT EXISTS {} ON {table} ({keys}) WHERE deleted = 0;",
                quote(&format!("tx_{}_{reference}", index.collection)),
            ))?;
        }
    }
    for (key, _) in &index.keys {
        if through::split(key).is_none()
            || has_column(conn, &index.collection, &format!("t_{key}"))?
        {
            continue;
        }
        let kind = model
            .key_field(&index.collection, key)
            .map_or("BLOB", column_type);
        conn.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {} {kind};",
            through::through_column(key)
        ))?;
    }
    Ok(())
}

/// Bytes as lower-case hex.
pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
