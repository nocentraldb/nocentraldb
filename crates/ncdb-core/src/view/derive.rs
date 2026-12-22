//! Step 4 of the fold, Derive (RFC 0006, "One change"), for indexes
//! through a reference (RFC 0018, "How the view keeps it"): inside the
//! fold's transaction, after the change is folded, the view fills the
//! through columns (`super::through`) of every row the change touched from
//! both sides. A touched referencing object reads its target where it
//! resolves; a touched object that may be a target fills the rows that
//! name it, found through an index on their reference, in its own space
//! and in each space its traces of moves lead back to. The columns are a
//! function of the rows the member holds, so the order in which
//! referencing objects and targets arrive does not change them.
//!
//! A row whose through columns change counts as touched, in its own space,
//! so that a subscription on a through index runs again when its target
//! changes in another space.

use std::cell::{RefCell, RefMut};
use std::collections::{BTreeMap, BTreeSet};

use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, Statement, params, params_from_iter};

use super::Error;
use super::model::Model;
use super::schema::{column, rows};
use super::state::ObjectState;
use super::through::{Through, target_column, through_column};
use crate::ids::{ObjectId, SpaceId};
use crate::object::Object;
use crate::reference::{self, MAX_TRACES, Status, Target};

/// The statements of one pass of Derive, each prepared once: a change
/// that names a target many rows name, or a fill of every row, runs the
/// same few statements many times.
pub(super) struct Cached<'c> {
    conn: &'c Connection,
    statements: RefCell<BTreeMap<String, Statement<'c>>>,
}

impl<'c> Cached<'c> {
    pub(super) fn new(conn: &'c Connection) -> Cached<'c> {
        Cached {
            conn,
            statements: RefCell::new(BTreeMap::new()),
        }
    }

    /// The statement of `sql`, prepared on its first use. It is held only
    /// while one call runs it.
    pub(super) fn prepare(&self, sql: &str) -> Result<RefMut<'_, Statement<'c>>, Error> {
        let mut statements = self.statements.borrow_mut();
        if !statements.contains_key(sql) {
            let statement = self.conn.prepare(sql)?;
            statements.insert(sql.to_owned(), statement);
        }
        Ok(RefMut::map(statements, |statements| {
            statements.get_mut(sql).expect("prepared above")
        }))
    }
}

/// What Derive touched beyond the change's own rows, by space.
pub(super) type Touched = BTreeMap<SpaceId, BTreeSet<(String, ObjectId)>>;

/// Fills the through columns that the rows `touched` in `space` change,
/// and says which rows of other objects, in any space, it changed.
pub(super) fn derive(
    conn: &Connection,
    model: &Model,
    space: SpaceId,
    touched: &BTreeSet<(String, ObjectId)>,
) -> Result<Touched, Error> {
    let throughs = model.throughs();
    let mut derived = Touched::new();
    if throughs.is_empty() {
        return Ok(derived);
    }
    let conn = &Cached::new(conn);
    for (collection, object) in touched {
        for through in &throughs {
            if through.collection == *collection {
                fill_row(conn, through, space, *object)?;
            }
            if !through.targets.contains(collection) {
                continue;
            }
            for named in traced_back(conn, space, *object)? {
                let target = Target {
                    space: named,
                    object: *object,
                };
                for (row_space, row) in fill_naming(conn, through, target)? {
                    derived
                        .entry(row_space)
                        .or_default()
                        .insert((through.collection.clone(), row));
                }
            }
        }
    }
    Ok(derived)
}

/// Fills every through column of the view, as after a rebuild or when a
/// through index is added: once per target its rows name; and the stored
/// files the objects refer to (`super::file_references`).
pub(super) fn fill_all(conn: &Connection, model: &Model) -> Result<(), Error> {
    super::file_references::fill_all(conn, model)?;
    let conn = &Cached::new(conn);
    for through in model.throughs() {
        for target in named(conn, &through, "1")? {
            fill_naming(conn, &through, target)?;
        }
    }
    Ok(())
}

/// Fills again every through column whose target resolves in `space`:
/// after the person keys of the space changed, so that a personal value it
/// held follows its field, an erased one included (RFC 0018, "How the view
/// keeps it", a shred).
pub(super) fn fill_resolved_in(
    conn: &Connection,
    model: &Model,
    space: SpaceId,
) -> Result<(), Error> {
    let conn = &Cached::new(conn);
    for through in model.throughs() {
        let condition = format!(
            "substr({}, 1, 16) = x'{}'",
            target_column(&through.reference),
            super::schema::hex(&space.0)
        );
        for target in named(conn, &through, &condition)? {
            fill_naming(conn, &through, target)?;
        }
    }
    Ok(())
}

/// The targets the rows of a through's collection that meet `condition`
/// name, each once: for a link, in the row's own space.
fn named(conn: &Cached<'_>, through: &Through, condition: &str) -> Result<Vec<Target>, Error> {
    let reference = column(&through.reference);
    let selected = if through.link {
        format!("space_id || {reference}")
    } else {
        reference.clone()
    };
    let mut statement = conn.prepare(&format!(
        "SELECT DISTINCT {selected} FROM {} WHERE {reference} IS NOT NULL AND deleted = 0 AND {condition}",
        rows(&through.collection)
    ))?;
    let found = statement
        .query_map([], |row| row.get::<_, Vec<u8>>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(found.iter().filter_map(|bytes| target_of(bytes)).collect())
}

/// A target from the 32 bytes of its space id and object id.
fn target_of(bytes: &[u8]) -> Option<Target> {
    (bytes.len() == 32).then(|| Target {
        space: SpaceId(bytes[..16].try_into().expect("16 bytes")),
        object: ObjectId(bytes[16..].try_into().expect("16 bytes")),
    })
}

fn id_pair((space, object): (Vec<u8>, Vec<u8>)) -> Option<(SpaceId, ObjectId)> {
    Some((
        SpaceId(space.try_into().ok()?),
        ObjectId(object.try_into().ok()?),
    ))
}

/// The spaces whose copy of `object` may be named by a reference that
/// resolves to the one in `space`: `space` itself, and each space its
/// moves came from, as far as the traces lead.
fn traced_back(conn: &Cached<'_>, space: SpaceId, object: ObjectId) -> Result<Vec<SpaceId>, Error> {
    let mut spaces = vec![space];
    let mut at = space;
    for _ in 0..MAX_TRACES {
        let Some(from) = object_in(conn, at, object)?.and_then(|o| o.moved_from()) else {
            break;
        };
        if spaces.contains(&from) {
            break;
        }
        spaces.push(from);
        at = from;
    }
    Ok(spaces)
}

/// The object's creates, deletes and moves in `space`, if the view holds
/// any.
fn object_in(conn: &Cached<'_>, space: SpaceId, object: ObjectId) -> Result<Option<Object>, Error> {
    let bytes: Option<Vec<u8>> = conn
        .prepare("SELECT state FROM objects WHERE space_id = ?1 AND object_id = ?2")?
        .query_row(params![space.0, object.0], |row| row.get(0))
        .optional()?;
    bytes
        .map(|bytes| Ok(ObjectState::read(&bytes)?.object()))
        .transpose()
}

/// Whether the member holds a copy of `space`: its log holds a change.
fn holds(conn: &Cached<'_>, space: SpaceId) -> Result<bool, Error> {
    Ok(conn
        .prepare("SELECT EXISTS (SELECT 1 FROM log WHERE space_id = ?1)")?
        .query_row([space.0], |row| row.get(0))?)
}

/// Where the reference of the row `object` of `space` resolves, as RFC
/// 0004's resolution reads it (RFC 0018, "Which rows it holds"): the space
/// whose copy holds the target, and the target's collection, or `None`
/// when it is not ok.
fn resolve(
    conn: &Cached<'_>,
    through: &Through,
    space: SpaceId,
    target: Target,
) -> Result<Option<(SpaceId, String)>, Error> {
    // The copies the resolution reads: each space a trace leads to.
    let mut copies: BTreeMap<SpaceId, BTreeMap<ObjectId, Object>> = BTreeMap::new();
    let mut at = target.space;
    for _ in 0..=MAX_TRACES {
        if copies.contains_key(&at) || !holds(conn, at)? {
            break;
        }
        let object = object_in(conn, at, target.object)?;
        let next = object.as_ref().and_then(Object::moved_to);
        let mut copy = BTreeMap::new();
        if let Some(object) = object {
            copy.insert(target.object, object);
        }
        copies.insert(at, copy);
        match next {
            Some(to) => at = to,
            None => break,
        }
    }
    let value = reference::value(target);
    let (status, found) = reference::status(space, &through.targets, &value, &copies);
    Ok(match (status, found) {
        (Status::Ok, Some(found)) => copies
            .get(&found)
            .and_then(|copy| copy.get(&target.object))
            .and_then(|object| match object.collection().value?.value {
                crate::cbor::Value::Text(collection) => Some((found, collection)),
                _ => None,
            }),
        _ => None,
    })
}

/// The through columns of a row of `through` whose reference names
/// `target`, held by an object in `holder`: where it resolves and the
/// target's values, or every one `NULL` when it does not resolve.
fn values(
    conn: &Cached<'_>,
    through: &Through,
    holder: SpaceId,
    target: Target,
) -> Result<Vec<Sql>, Error> {
    let mut new = vec![Sql::Null; through.fields.len() + 1];
    let Some((found, collection)) = resolve(conn, through, holder, target)? else {
        return Ok(new);
    };
    new[0] = Sql::Blob([found.0, target.object.0].concat());
    let selected: Vec<String> = through.fields.iter().map(|field| column(field)).collect();
    let read: Option<Vec<Sql>> = conn
        .prepare(&format!(
            "SELECT {} FROM {} WHERE space_id = ?1 AND object_id = ?2",
            selected.join(", "),
            rows(&collection)
        ))?
        .query_row(params![found.0, target.object.0], |row| {
            (0..selected.len()).map(|i| row.get::<_, Sql>(i)).collect()
        })
        .optional()?;
    if let Some(read) = read {
        new[1..].clone_from_slice(&read);
    }
    Ok(new)
}

/// Writes `new` into the through columns of the rows of `through` that
/// `rows` selects with `selection`, where they differ, and gives the rows
/// it changed.
fn write(
    conn: &Cached<'_>,
    through: &Through,
    selection: &str,
    mut values: Vec<Sql>,
    new: Vec<Sql>,
) -> Result<Vec<(SpaceId, ObjectId)>, Error> {
    let mut columns = vec![target_column(&through.reference)];
    columns.extend(
        through
            .fields
            .iter()
            .map(|field| through_column(&format!("{}.{field}", through.reference))),
    );
    let at = values.len();
    let set: Vec<String> = columns
        .iter()
        .enumerate()
        .map(|(i, name)| format!("{name} = ?{}", at + i + 1))
        .collect();
    let differs: Vec<String> = columns
        .iter()
        .enumerate()
        .map(|(i, name)| format!("{name} IS NOT ?{}", at + i + 1))
        .collect();
    values.extend(new);
    let mut statement = conn.prepare(&format!(
        "UPDATE {} SET {} WHERE {selection} AND ({}) RETURNING space_id, object_id",
        rows(&through.collection),
        set.join(", "),
        differs.join(" OR "),
    ))?;
    let changed = statement
        .query_map(params_from_iter(values), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<Result<Vec<(Vec<u8>, Vec<u8>)>, _>>()?;
    Ok(changed.into_iter().filter_map(id_pair).collect())
}

/// Fills the through columns of every row of `through`, not deleted,
/// whose reference names `target`, and gives the rows it changed. The rows
/// in the target's space hold an in-space reference, which resolves as a
/// link does; those in any other space a cross-space one (RFC 0018, "One reference type").
fn fill_naming(
    conn: &Cached<'_>,
    through: &Through,
    target: Target,
) -> Result<Vec<(SpaceId, ObjectId)>, Error> {
    let reference = column(&through.reference);
    let space = Sql::Blob(target.space.0.to_vec());
    let in_space = values(conn, through, target.space, target)?;
    if through.link {
        return write(
            conn,
            through,
            &format!("{reference} = ?1 AND space_id = ?2 AND deleted = 0"),
            vec![Sql::Blob(target.object.0.to_vec()), space],
            in_space,
        );
    }
    let value = Sql::Blob([target.space.0, target.object.0].concat());
    let mut changed = write(
        conn,
        through,
        &format!("{reference} = ?1 AND space_id = ?2 AND deleted = 0"),
        vec![value.clone(), space.clone()],
        in_space,
    )?;
    // Any space but the target's reads the reference the same way.
    let holder = SpaceId(target.space.0.map(|byte| !byte));
    let cross = values(conn, through, holder, target)?;
    changed.extend(write(
        conn,
        through,
        &format!("{reference} = ?1 AND space_id IS NOT ?2 AND deleted = 0"),
        vec![value, space],
        cross,
    )?);
    Ok(changed)
}

/// Fills the through columns of `through` in the row `object` of `space`.
fn fill_row(
    conn: &Cached<'_>,
    through: &Through,
    space: SpaceId,
    object: ObjectId,
) -> Result<(), Error> {
    let reference: Option<Option<Vec<u8>>> = conn
        .prepare(&format!(
            "SELECT {} FROM {} WHERE space_id = ?1 AND object_id = ?2",
            column(&through.reference),
            rows(&through.collection)
        ))?
        .query_row(params![space.0, object.0], |row| row.get(0))
        .optional()?;
    let Some(reference) = reference else {
        return Ok(());
    };
    let target = match reference {
        Some(bytes) if through.link => {
            <[u8; 16]>::try_from(bytes.as_slice())
                .ok()
                .map(|id| Target {
                    space,
                    object: ObjectId(id),
                })
        }
        Some(bytes) => target_of(&bytes),
        None => None,
    };
    let new = match target {
        Some(target) => values(conn, through, space, target)?,
        None => vec![Sql::Null; through.fields.len() + 1],
    };
    write(
        conn,
        through,
        "space_id = ?1 AND object_id = ?2",
        vec![Sql::Blob(space.0.to_vec()), Sql::Blob(object.0.to_vec())],
        new,
    )?;
    Ok(())
}

impl super::View {
    /// Where each reference that the declared index `index` of
    /// `collection` reads through resolves for the row `object` of
    /// `space`, in the order of the index's keys: the reference's name, the
    /// space whose copy holds the target and its object id. A reference
    /// that does not resolve is left out (RFC 0018, "The form": the query's
    /// `$targets`).
    pub fn through_targets(
        &self,
        collection: &str,
        index: &str,
        space: SpaceId,
        object: ObjectId,
    ) -> Result<Vec<(String, SpaceId, ObjectId)>, Error> {
        let index = self
            .model
            .index(collection, index)
            .ok_or(Error::Query(super::QueryError::UnknownIndex))?;
        let mut targets = Vec::new();
        for reference in super::through::references(index) {
            let value: Option<Option<Vec<u8>>> = self
                .conn
                .query_row(
                    &format!(
                        "SELECT {} FROM {} WHERE space_id = ?1 AND object_id = ?2",
                        target_column(reference),
                        rows(collection)
                    ),
                    params![space.0, object.0],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(Some(bytes)) = value
                && bytes.len() == 32
            {
                targets.push((
                    reference.to_owned(),
                    SpaceId(bytes[..16].try_into().expect("16 bytes")),
                    ObjectId(bytes[16..].try_into().expect("16 bytes")),
                ));
            }
        }
        Ok(targets)
    }
}
