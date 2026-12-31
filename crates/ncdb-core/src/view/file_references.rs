//! The stored files the objects refer to (RFC 0006, "Where the view
//! lives"; pm, 2026-12-21, NOC-853).
//!
//! The table `file_references` holds one row for each field of an object
//! and each stored file a write of that field referred to: `space_id`,
//! `collection`, `object_id`, `field`, `file_id`, `author`, the member
//! whose write of the file arrived first in this device's log, `folded`,
//! that write's change's local position in `log`, the order in which its
//! changes arrived on this device, and `live`, 1 while the field's winning
//! value refers to the file in a live object. A personal field counts with
//! the values this member reads, opened with their person keys; a value
//! whose key the view does not hold gives no row. A new value, a clear
//! and the object's deletion leave the row with `live` 0, so a file keeps
//! its writer; a restore makes it live again, as the fold does. The old
//! space keeps nothing of a moved object's fields, its files' ids included
//! (RFC 0016; pm, 2026-12-22), so a move removes its rows there. The merge
//! state keeps every write, live or replaced, so the rows are a function
//! of the log.
//!
//! Derive keeps it: after each change, for the objects the change touched;
//! after a refold, a rebuild or a migration, for every object; and when
//! the person keys of a space change, for its objects with personal
//! fields. It is part of the view, so folding the log again fills it anew.
//!
//! It is created with `CREATE TABLE IF NOT EXISTS` on every open, and the
//! view format version stays 2: a core that does not know the table
//! ignores it (pm, 2026-12-21, NOC-853). Such a core folds without keeping
//! it, so `meta` records how far it was kept: under `file_references_log`
//! the highest local position of `log` when it was last kept, and under
//! `file_references_model` the hash of the model its rows were read by.
//! Every append records the first again. An open that finds either one
//! differing from the view, as after an older core appended to the log or
//! refolded by another model, or missing, as in a view from before the
//! table, fills the table anew.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};

use super::derive::Cached;
use super::fold::{NO_KEYS, PersonKeys};
use super::model::{Field, Model};
use super::schema::{hex, meta, states_in};
use super::state::{self, ObjectState};
use super::{Error, View};
use crate::basic::{BasicValue, Kind};
use crate::cbor::Value;
use crate::field::FieldType;
use crate::file_reference::FileReference;
use crate::ids::{MemberId, ObjectId, SpaceId};
use crate::object::Object;
use crate::personal::{self, Place, Sealed};
use crate::sealed_file::FileId;
use crate::texts;

/// Where `meta` records the highest local position of `log` when the table
/// was last kept.
const LOG: &str = "file_references_log";

/// Where `meta` records the hash of the model the table was read by.
const MODEL: &str = "file_references_model";

/// A field of a live object whose value is a stored file's reference.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReferencedFile {
    /// The object's space.
    pub space: SpaceId,
    /// The object's collection.
    pub collection: String,
    /// The object.
    pub object: ObjectId,
    /// The field.
    pub field: String,
    /// The file its reference names.
    pub file: FileId,
}

/// The fields of `collection` that hold a stored file's reference.
fn stored_fields<'m>(model: &'m Model, collection: &str) -> Vec<(&'m str, &'m BasicValue)> {
    model
        .collections
        .get(collection)
        .into_iter()
        .flatten()
        .filter_map(|(name, field)| match field {
            Field::Basic(basic) if matches!(basic.kind, Kind::StoredFile) => {
                Some((name.as_str(), basic))
            }
            _ => None,
        })
        .collect()
}

fn corrupt() -> Error {
    Error::Corrupt(texts::UNREADABLE_OBJECT_ID)
}

fn object_id(bytes: Vec<u8>) -> Result<ObjectId, Error> {
    Ok(ObjectId(bytes.try_into().map_err(|_| corrupt())?))
}

/// Keeps the rows of the objects `touched` in `space`, reading personal
/// values with `keys`.
pub(super) fn refresh(
    conn: &Connection,
    model: &Model,
    space: SpaceId,
    touched: &BTreeSet<(String, ObjectId)>,
    keys: &PersonKeys,
) -> Result<(), Error> {
    let cached = Cached::new(conn);
    for (collection, object) in touched {
        refresh_object(&cached, model, keys, space, collection, *object)?;
    }
    Ok(())
}

/// Fills the table anew for every object, without person keys, and
/// records how far it was kept.
pub(super) fn fill_all(conn: &Connection, model: &Model) -> Result<(), Error> {
    conn.execute("DELETE FROM file_references", [])?;
    let cached = Cached::new(conn);
    for collection in model.collections.keys() {
        for (space, object) in objects_with(conn, model, collection, None)? {
            refresh_object(&cached, model, &NO_KEYS, space, collection, object)?;
        }
    }
    mark(conn)?;
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT DO UPDATE SET value = excluded.value",
        params![MODEL, hex(&model.hash())],
    )?;
    Ok(())
}

/// Keeps the rows of the objects of `space` with a personal field that
/// holds a stored file, after the person keys of the space changed.
pub(super) fn fill_personal(
    conn: &Connection,
    model: &Model,
    space: SpaceId,
    keys: &PersonKeys,
) -> Result<(), Error> {
    for collection in model.personal.keys() {
        let personal = stored_fields(model, collection)
            .into_iter()
            .any(|(name, _)| model.person(collection, name).is_some());
        if !personal {
            continue;
        }
        let cached = Cached::new(conn);
        for (space, object) in objects_with(conn, model, collection, Some(space))? {
            refresh_object(&cached, model, keys, space, collection, object)?;
        }
    }
    Ok(())
}

/// Records the highest local position of `log`: the table is kept up to
/// it.
pub(super) fn mark(conn: &Connection) -> Result<(), Error> {
    conn.execute(
        "INSERT INTO meta (key, value)
         VALUES (?1, (SELECT CAST(coalesce(max(local_position), 0) AS TEXT) FROM log))
         ON CONFLICT DO UPDATE SET value = excluded.value",
        [LOG],
    )?;
    Ok(())
}

/// Fills the table anew when `meta` says it was not kept up to the log or
/// by `model`, as after a core that does not know it folded.
pub(super) fn catch_up(conn: &Connection, model: &Model) -> Result<(), Error> {
    let highest: i64 = conn.query_row(
        "SELECT coalesce(max(local_position), 0) FROM log",
        [],
        |row| row.get(0),
    )?;
    let kept = meta(conn, LOG)?.as_deref() == Some(highest.to_string().as_str())
        && meta(conn, MODEL)?.as_deref() == Some(hex(&model.hash()).as_str());
    if kept {
        return Ok(());
    }
    fill_all(conn, model)
}

/// The objects of `collection`, in `space` or in every space, with a state
/// of a field that holds a stored file.
fn objects_with(
    conn: &Connection,
    model: &Model,
    collection: &str,
    space: Option<SpaceId>,
) -> Result<BTreeSet<(SpaceId, ObjectId)>, Error> {
    let mut objects = BTreeSet::new();
    for (name, _) in stored_fields(model, collection) {
        let mut select = conn.prepare(&format!(
            "SELECT space_id, object_id FROM {} WHERE field = ?1
             AND (?2 IS NULL OR space_id = ?2)",
            states_in("", collection)
        ))?;
        let rows = select.query_map(params![name, space.map(|space| space.0)], |row| {
            Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?;
        for row in rows {
            let (space, object) = row?;
            let space = SpaceId(space.try_into().map_err(|_| corrupt())?);
            objects.insert((space, object_id(object)?));
        }
    }
    Ok(objects)
}

/// The stored file `value` refers to: opened with its person key for a
/// personal field, as this member reads it.
fn file_of(value: &Value, personal: Option<&PersonKeys>, place: Place<'_>) -> Option<FileId> {
    let Some(keys) = personal else {
        return FileReference::from_value(value).ok().map(|r| r.id);
    };
    let sealed = Sealed::from_value(value)?;
    let key = keys.get(&sealed.person_key)?;
    let place = Place {
        person_key: sealed.person_key,
        ..place
    };
    let opened = personal::open(key, &place, &sealed.bytes).ok()?;
    FileReference::from_value(&opened).ok().map(|r| r.id)
}

/// Keeps the rows of `object` of `collection` in `space`.
fn refresh_object(
    conn: &Cached<'_>,
    model: &Model,
    keys: &PersonKeys,
    space: SpaceId,
    collection: &str,
    object: ObjectId,
) -> Result<(), Error> {
    let fields = stored_fields(model, collection);
    if fields.is_empty() {
        return Ok(());
    }
    let known: Option<Vec<u8>> = conn
        .prepare("SELECT state FROM objects WHERE space_id = ?1 AND object_id = ?2")?
        .query_row(params![space.0, object.0], |row| row.get(0))
        .optional()?;
    let state_of = match known {
        Some(bytes) => ObjectState::read(&bytes)?.object(),
        None => Object::default(),
    };
    conn.prepare(
        "DELETE FROM file_references
         WHERE space_id = ?1 AND collection = ?2 AND object_id = ?3",
    )?
    .execute(params![space.0, collection, object.0])?;
    // The old space keeps nothing of a moved object's fields, its files'
    // ids included (RFC 0016; pm, 2026-12-22).
    if state_of.moved_to().is_some() {
        return Ok(());
    }
    let live = !state_of.is_deleted();
    let states = format!(
        "SELECT state FROM {} WHERE space_id = ?1 AND object_id = ?2 AND field = ?3",
        states_in("", collection)
    );
    for (name, field_type) in fields {
        let bytes: Option<Vec<u8>> = conn
            .prepare(&states)?
            .query_row(params![space.0, object.0, name], |row| row.get(0))
            .optional()?;
        let Some(bytes) = bytes else { continue };
        let state = state::basic(&bytes)?;
        let personal = model.person(collection, name).is_some();
        // The field's place; the sealed value names its person key.
        let file = |value: &Value| {
            let place = Place {
                space,
                object,
                person_key: [0; 16],
                collection,
                field: name,
            };
            file_of(value, personal.then_some(keys), place)
        };
        let winning = field_type
            .read(&state)
            .value
            .filter(|winner| winner.known || personal)
            .and_then(|winner| file(&winner.value));
        // Of each file, the write that arrived first.
        let mut first: BTreeMap<FileId, (i64, MemberId)> = BTreeMap::new();
        for write in state.writes() {
            let Some(id) = file(&write.value) else {
                continue;
            };
            let folded: i64 = conn
                .prepare("SELECT local_position FROM log WHERE space_id = ?1 AND change_id = ?2")?
                .query_row(params![space.0, write.id.change.0], |row| row.get(0))
                .optional()?
                .unwrap_or(i64::MAX);
            let earlier = first.get(&id).is_none_or(|(at, _)| folded < *at);
            if earlier {
                first.insert(id, (folded, write.author));
            }
        }
        for (id, (folded, author)) in first {
            conn.prepare(
                "INSERT INTO file_references
                 (space_id, collection, object_id, field, file_id, author, folded, live)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?
            .execute(params![
                space.0,
                collection,
                object.0,
                name,
                id.0,
                author.0,
                folded,
                live && winning == Some(id)
            ])?;
        }
    }
    Ok(())
}

impl View {
    /// The member who wrote the file `id` into `space`: of the references
    /// to it, live ones first, the one that arrived first in this device's
    /// log. `None` for a file no write in the view referred to.
    pub fn file_author(&self, space: SpaceId, id: FileId) -> Result<Option<MemberId>, Error> {
        let author: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT author FROM file_references WHERE space_id = ?1 AND file_id = ?2
                 ORDER BY live DESC, folded, collection, object_id, field LIMIT 1",
                params![space.0, id.0],
                |row| row.get(0),
            )
            .optional()?;
        author
            .map(|bytes| Ok(MemberId(bytes.try_into().map_err(|_| corrupt())?)))
            .transpose()
    }

    /// The local position of the first change in this device's log whose
    /// write referred to the file `id` in `space`, live or replaced since:
    /// a push sends no change from there on before the file went up (RFC
    /// 0022, "Without a relay"; NOC-1097). `None` for a file no write in
    /// the view referred to.
    pub fn first_reference_position(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> Result<Option<u64>, Error> {
        let at: Option<i64> = self.conn.query_row(
            "SELECT MIN(folded) FROM file_references WHERE space_id = ?1 AND file_id = ?2",
            params![space.0, id.0],
            |row| row.get(0),
        )?;
        at.map(|at| u64::try_from(at).map_err(|_| corrupt()))
            .transpose()
    }

    /// Every object field whose write referred to the file `id` in
    /// `space`: live references first, then in the order their writes
    /// arrived on this device. A field's value names the file's reference,
    /// with its key, while its reference is live. Empty for a file no write
    /// in the view referred to.
    pub fn file_places(&self, space: SpaceId, id: FileId) -> Result<Vec<ReferencedFile>, Error> {
        let mut select = self.conn.prepare(
            "SELECT collection, object_id, field FROM file_references
             WHERE space_id = ?1 AND file_id = ?2
             ORDER BY live DESC, folded, collection, object_id, field",
        )?;
        let rows = select.query_map(params![space.0, id.0], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Vec<u8>>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut places = Vec::new();
        for row in rows {
            let (collection, object, field) = row?;
            places.push(ReferencedFile {
                space,
                collection,
                object: object_id(object)?,
                field,
                file: id,
            });
        }
        Ok(places)
    }

    /// Every live reference to a stored file this device does not hold, in
    /// the order of space, collection, object and field.
    pub fn referenced_files_not_held(&self) -> Result<Vec<ReferencedFile>, Error> {
        self.referenced_not_held(None)
    }

    /// [`View::referenced_files_not_held`] in `space` alone.
    pub fn referenced_files_not_held_in(
        &self,
        space: SpaceId,
    ) -> Result<Vec<ReferencedFile>, Error> {
        self.referenced_not_held(Some(space))
    }

    fn referenced_not_held(&self, space: Option<SpaceId>) -> Result<Vec<ReferencedFile>, Error> {
        let mut select = self.conn.prepare(
            "SELECT r.space_id, r.collection, r.object_id, r.field, r.file_id
             FROM file_references r
             WHERE r.live = 1 AND (?1 IS NULL OR r.space_id = ?1)
             AND NOT EXISTS (SELECT 1 FROM stored_files s
                             WHERE s.space_id = r.space_id AND s.file_id = r.file_id)
             ORDER BY r.space_id, r.collection, r.object_id, r.field",
        )?;
        let rows = select.query_map(params![space.map(|space| space.0)], |row| {
            Ok((
                row.get::<_, Vec<u8>>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Vec<u8>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Vec<u8>>(4)?,
            ))
        })?;
        let mut files = Vec::new();
        for row in rows {
            let (space, collection, object, field, file) = row?;
            files.push(ReferencedFile {
                space: SpaceId(space.try_into().map_err(|_| corrupt())?),
                collection,
                object: object_id(object)?,
                field,
                file: FileId(file.try_into().map_err(|_| corrupt())?),
            });
        }
        Ok(files)
    }
}
