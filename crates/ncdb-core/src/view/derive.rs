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

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use super::Error;
use super::model::Model;
use super::schema::{column, rows};
use super::state::ObjectState;
use super::through::{Through, target_column, through_column};
use crate::ids::{ObjectId, SpaceId};
use crate::object::Object;
use crate::reference::{self, MAX_TRACES, Status, Target};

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
    for (collection, object) in touched {
        for through in &throughs {
            if through.collection == *collection {
                fill(conn, through, space, *object)?;
            }
            if !through.targets.contains(collection) {
                continue;
            }
            for named in traced_back(conn, space, *object)? {
                for (row_space, row) in naming(conn, through, named, *object)? {
                    if fill(conn, through, row_space, row)? {
                        derived
                            .entry(row_space)
                            .or_default()
                            .insert((through.collection.clone(), row));
                    }
                }
            }
        }
    }
    Ok(derived)
}

/// Fills every through column of the view, as after a rebuild or when a
/// through index is added.
pub(super) fn fill_all(conn: &Connection, model: &Model) -> Result<(), Error> {
    for through in model.throughs() {
        for (space, object) in ids(conn, &through, "1")? {
            fill(conn, &through, space, object)?;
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
    for through in model.throughs() {
        let condition = format!(
            "substr({}, 1, 16) = x'{}'",
            target_column(&through.reference),
            super::schema::hex(&space.0)
        );
        for (row_space, object) in ids(conn, &through, &condition)? {
            fill(conn, &through, row_space, object)?;
        }
    }
    Ok(())
}

/// The ids of the rows of a through's collection that meet `condition`.
fn ids(
    conn: &Connection,
    through: &Through,
    condition: &str,
) -> Result<Vec<(SpaceId, ObjectId)>, Error> {
    let mut statement = conn.prepare(&format!(
        "SELECT space_id, object_id FROM {} WHERE {condition}",
        rows(&through.collection)
    ))?;
    let found = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<(Vec<u8>, Vec<u8>)>, _>>()?;
    Ok(found.into_iter().filter_map(id_pair).collect())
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
fn traced_back(conn: &Connection, space: SpaceId, object: ObjectId) -> Result<Vec<SpaceId>, Error> {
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

/// The rows of a through's collection, not deleted, whose reference names
/// `object` in `space`.
fn naming(
    conn: &Connection,
    through: &Through,
    space: SpaceId,
    object: ObjectId,
) -> Result<Vec<(SpaceId, ObjectId)>, Error> {
    let table = rows(&through.collection);
    let reference = column(&through.reference);
    let (sql, values) = if through.link {
        (
            format!(
                "SELECT space_id, object_id FROM {table}
                 WHERE {reference} = ?1 AND space_id = ?2 AND deleted = 0"
            ),
            vec![object.0.to_vec(), space.0.to_vec()],
        )
    } else {
        (
            format!(
                "SELECT space_id, object_id FROM {table} WHERE {reference} = ?1 AND deleted = 0"
            ),
            vec![[space.0, object.0].concat()],
        )
    };
    let mut statement = conn.prepare(&sql)?;
    let found = statement
        .query_map(params_from_iter(values), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<Result<Vec<(Vec<u8>, Vec<u8>)>, _>>()?;
    Ok(found.into_iter().filter_map(id_pair).collect())
}

/// The object's creates, deletes and moves in `space`, if the view holds
/// any.
fn object_in(conn: &Connection, space: SpaceId, object: ObjectId) -> Result<Option<Object>, Error> {
    let bytes: Option<Vec<u8>> = conn
        .prepare("SELECT state FROM objects WHERE space_id = ?1 AND object_id = ?2")?
        .query_row(params![space.0, object.0], |row| row.get(0))
        .optional()?;
    bytes
        .map(|bytes| Ok(ObjectState::read(&bytes)?.object()))
        .transpose()
}

/// Whether the member holds a copy of `space`: its log holds a change.
fn holds(conn: &Connection, space: SpaceId) -> Result<bool, Error> {
    Ok(conn
        .prepare("SELECT EXISTS (SELECT 1 FROM log WHERE space_id = ?1)")?
        .query_row([space.0], |row| row.get(0))?)
}

/// Where the reference of the row `object` of `space` resolves, as RFC
/// 0004's resolution reads it (RFC 0018, "Which rows it holds"): the space
/// whose copy holds the target, and the target's collection, or `None`
/// when it is not ok.
fn resolve(
    conn: &Connection,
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

/// Fills the through columns of `through` in the row `object` of `space`,
/// and says whether they changed.
fn fill(
    conn: &Connection,
    through: &Through,
    space: SpaceId,
    object: ObjectId,
) -> Result<bool, Error> {
    let table = rows(&through.collection);
    let keys: Vec<String> = through
        .fields
        .iter()
        .map(|field| format!("{}.{field}", through.reference))
        .collect();
    let mut columns = vec![
        column(&through.reference),
        target_column(&through.reference),
    ];
    columns.extend(keys.iter().map(|key| through_column(key)));
    let old: Option<Vec<Sql>> = conn
        .prepare(&format!(
            "SELECT {} FROM {table} WHERE space_id = ?1 AND object_id = ?2",
            columns.join(", ")
        ))?
        .query_row(params![space.0, object.0], |row| {
            (0..columns.len()).map(|i| row.get::<_, Sql>(i)).collect()
        })
        .optional()?;
    let Some(old) = old else {
        return Ok(false);
    };
    let target = match &old[0] {
        Sql::Blob(bytes) if through.link => bytes.as_slice().try_into().ok().map(|id| Target {
            space,
            object: ObjectId(id),
        }),
        Sql::Blob(bytes) if bytes.len() == 32 => Some(Target {
            space: SpaceId(bytes[..16].try_into().expect("16 bytes")),
            object: ObjectId(bytes[16..].try_into().expect("16 bytes")),
        }),
        _ => None,
    };
    let resolved = match target {
        Some(target) => resolve(conn, through, space, target)?.map(|at| (target.object, at)),
        None => None,
    };
    let mut new = vec![Sql::Null; keys.len() + 1];
    if let Some((target, (found, collection))) = resolved {
        new[0] = Sql::Blob([found.0, target.0].concat());
        let values: Option<Vec<Sql>> = conn
            .prepare(&format!(
                "SELECT {} FROM {} WHERE space_id = ?1 AND object_id = ?2",
                through
                    .fields
                    .iter()
                    .map(|field| column(field))
                    .collect::<Vec<_>>()
                    .join(", "),
                rows(&collection)
            ))?
            .query_row(params![found.0, target.0], |row| {
                (0..through.fields.len())
                    .map(|i| row.get::<_, Sql>(i))
                    .collect()
            })
            .optional()?;
        if let Some(values) = values {
            new[1..].clone_from_slice(&values);
        }
    }
    if new[..] == old[1..] {
        return Ok(false);
    }
    let set: Vec<String> = columns[1..]
        .iter()
        .enumerate()
        .map(|(i, name)| format!("{name} = ?{}", i + 3))
        .collect();
    let mut values = vec![Sql::Blob(space.0.to_vec()), Sql::Blob(object.0.to_vec())];
    values.extend(new);
    conn.prepare(&format!(
        "UPDATE {table} SET {} WHERE space_id = ?1 AND object_id = ?2",
        set.join(", ")
    ))?
    .execute(params_from_iter(values))?;
    Ok(true)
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
