//! The bridge's move (NOC-476; RFC 0016, "The SDK call and its notice"),
//! as the module docs of [`super`] list it:
//!
//! - `space.move` `{"space": id, "objects": [{"space": id, "collection":
//!   text, "id": id}], "destination": id}`: moves the objects with
//!   [`Space::move_objects`](crate::Space::move_objects). Answers
//!   `{"notice": notice, "ids": [id], "clearedLinks": u64, "conflicts":
//!   [{"id": id, "field": text}]}`, the ids in the order of `objects`.
//!
//! - `space.moves.laterEdits` `{"space": id}`: answers `[{"id": id,
//!   "space": id, "edits": [edit]}]`, each moved object with the space it
//!   moved to and its later edits (`Moves::later_edits`). An edit is
//!   `{"id": id, "collection": text, "change": id, "position": u64,
//!   "kind": text, ..}`, flat on its kind: `"set"` with `"field"` and
//!   `"value"` (`null` for a clear), `"add"` or `"remove"` with `"field"`
//!   and `"elements"`, and `"delete"`, `"restore"` or `"other"` with
//!   nothing more. The SDK reads `collection` to give each value as a read
//!   gives it, and leaves it out (Carsten, 2026-11-29, NOC-645, Q2).
//! - `space.moves.carryOver` `{"space": id, "edits": [{"id": id,
//!   "change": id, "position": u64}]}`: carries the edits so named over
//!   with `Moves::carry_over`, which takes them only as names. Answers
//!   `{"change": id, "ids": [id]}`, as `write` does.
//! - `space.moves.conflicts` `{"space": id}`: answers `[{"id": id,
//!   "space": id, "lost": [id]}]`, each object two moves sent to two spaces
//!   at once, with the space the winning move names and those the lost ones
//!   name (`Moves::conflicts`; NOC-645, Q4).
//!
//! A `get` of a trace answers `"$moved": {"space": id}` beside `$id`, with
//! no field set (`values::read`).

use std::str::FromStr;

use ncdb_core::cbor::Value;

use super::files::Issued;
use super::values::value_of;
use super::{Failed, entries, get, invalid, members, object_id, space_id, text};
use crate::db::Db;
use crate::error::{Error, ErrorCode};
use crate::id::ChangeId;
use crate::moves::{Edit, LaterEdit, LaterEdits};
use crate::object::Object;

/// The calls of this module, by name: `super` hands each call whose name
/// starts with `space.move` here, and any other such name is no call.
pub(super) async fn call(
    db: &Db,
    files: &Issued,
    call: &str,
    args: &Value,
) -> Result<Value, Failed> {
    match call {
        "space.move" => move_objects(db, args).await,
        "space.moves.laterEdits" => later_edits(db, files, args).await,
        "space.moves.carryOver" => carry_over(db, args).await,
        "space.moves.conflicts" => conflicts(db, args).await,
        other => Err(invalid(crate::texts::bridge::no_such_call(other))),
    }
}

/// `space.move`: each object is read first, so that one the database does
/// not hold is `notFound`, as the Rust SDK has it.
async fn move_objects(db: &Db, args: &Value) -> Result<Value, Failed> {
    let space = db.spaces().get(space_id(args)?).await?;
    let Some(Value::Array(named)) = get(args, "objects") else {
        return Err(invalid(crate::texts::bridge::OBJECTS_IS_ALIST));
    };
    let mut objects = Vec::with_capacity(named.len());
    for object in named {
        objects.push(read(db, object).await?);
    }
    let destination = text(args, "destination")?
        .parse()
        .map_err(|_| invalid(crate::texts::bridge::NOT_ASPACE_ID))?;
    let destination = db.spaces().get(destination).await?;
    let moved = space.move_objects(&objects, &destination).await?;
    let ids = moved
        .ids
        .iter()
        .map(|id| Value::Text(id.to_string()))
        .collect();
    let conflicts = moved
        .conflicts
        .iter()
        .map(|(id, field)| {
            entries([
                ("id", Value::Text(id.to_string())),
                ("field", Value::Text(field.clone())),
            ])
        })
        .collect();
    Ok(entries([
        ("notice", members::notice_of(moved.notice)),
        ("ids", Value::Array(ids)),
        (
            "clearedLinks",
            Value::Unsigned(u64::try_from(moved.cleared_links).unwrap_or(u64::MAX)),
        ),
        ("conflicts", Value::Array(conflicts)),
    ]))
}

/// The object `object` names, as `get` reads it.
async fn read(db: &Db, object: &Value) -> Result<Object, Failed> {
    if !matches!(object, Value::Map(_)) {
        return Err(invalid(crate::texts::bridge::OBJECTS_IS_ALIST));
    }
    let space = space_id(object)?;
    let collection = text(object, "collection")?;
    let id = object_id(object, "id")?;
    let read = db.spaces().get(space).await?.get(collection, id).await?;
    read.ok_or_else(|| {
        Error::new(
            ErrorCode::NotFound,
            crate::texts::error::no_such_object(id, collection),
        )
        .into()
    })
}

/// `space.moves.laterEdits`.
async fn later_edits(db: &Db, files: &Issued, args: &Value) -> Result<Value, Failed> {
    let space = db.spaces().get(space_id(args)?).await?;
    Ok(later_edits_of(&space.moves().later_edits().await?, files))
}

/// `space.moves.carryOver`.
async fn carry_over(db: &Db, args: &Value) -> Result<Value, Failed> {
    let space = db.spaces().get(space_id(args)?).await?;
    let written = space.moves().carry_over(&names(args)?).await?;
    Ok(entries([
        ("change", Value::Text(written.change.to_string())),
        (
            "ids",
            Value::Array(
                written
                    .ids
                    .iter()
                    .map(|id| Value::Text(id.to_string()))
                    .collect(),
            ),
        ),
    ]))
}

/// `space.moves.conflicts`.
async fn conflicts(db: &Db, args: &Value) -> Result<Value, Failed> {
    let space = db.spaces().get(space_id(args)?).await?;
    let conflicts = space.moves().conflicts().await?;
    Ok(Value::Array(
        conflicts
            .iter()
            .map(|conflict| {
                let lost = conflict
                    .lost
                    .iter()
                    .map(|space| Value::Text(space.to_string()))
                    .collect();
                entries([
                    ("id", Value::Text(conflict.id.to_string())),
                    ("space", Value::Text(conflict.moved_to.to_string())),
                    ("lost", Value::Array(lost)),
                ])
            })
            .collect(),
    ))
}

/// Each moved object's later edits, as `space.moves.laterEdits` answers
/// them.
pub(super) fn later_edits_of(later: &[LaterEdits], files: &Issued) -> Value {
    Value::Array(
        later
            .iter()
            .map(|object| {
                entries([
                    ("id", Value::Text(object.id.to_string())),
                    ("space", Value::Text(object.moved_to.to_string())),
                    (
                        "edits",
                        Value::Array(
                            object
                                .edits
                                .iter()
                                .map(|edit| edit_of(edit, files))
                                .collect(),
                        ),
                    ),
                ])
            })
            .collect(),
    )
}

/// One later edit, flat on its kind.
fn edit_of(edit: &LaterEdit, files: &Issued) -> Value {
    let mut fields = vec![
        ("id", Value::Text(edit.object.to_string())),
        ("collection", Value::Text(edit.collection.clone())),
        ("change", Value::Text(edit.change.to_string())),
        ("position", Value::Unsigned(edit.position)),
    ];
    let elements = |elements: &[crate::value::Value]| {
        Value::Array(
            elements
                .iter()
                .map(|element| value_of(element, files))
                .collect(),
        )
    };
    let (kind, rest) = match &edit.edit {
        Edit::Set { field, value } => (
            "set",
            vec![
                ("field", Value::Text(field.clone())),
                ("value", value_of(value, files)),
            ],
        ),
        Edit::Add { field, elements: e } => (
            "add",
            vec![
                ("field", Value::Text(field.clone())),
                ("elements", elements(e)),
            ],
        ),
        Edit::Remove { field, elements: e } => (
            "remove",
            vec![
                ("field", Value::Text(field.clone())),
                ("elements", elements(e)),
            ],
        ),
        Edit::Delete => ("delete", Vec::new()),
        Edit::Restore => ("restore", Vec::new()),
        Edit::Other => ("other", Vec::new()),
    };
    fields.push(("kind", Value::Text(kind.into())));
    fields.extend(rest);
    entries(fields)
}

/// The later edits `args` names: each only by its object, change and
/// position, which is all `Moves::carry_over` reads of them.
pub(super) fn names(args: &Value) -> Result<Vec<LaterEdit>, Failed> {
    let Some(Value::Array(edits)) = get(args, "edits") else {
        return Err(invalid(crate::texts::bridge::EDITS_IS_ALIST));
    };
    edits
        .iter()
        .map(|edit| {
            let change = ChangeId::from_str(text(edit, "change")?)
                .map_err(|_| invalid(crate::texts::bridge::NOT_ACHANGE_ID))?;
            let Some(Value::Unsigned(position)) = get(edit, "position") else {
                return Err(invalid(crate::texts::bridge::EDITS_IS_ALIST));
            };
            Ok(LaterEdit {
                object: object_id(edit, "id")?,
                collection: String::new(),
                change,
                position: *position,
                edit: Edit::Other,
            })
        })
        .collect()
}
