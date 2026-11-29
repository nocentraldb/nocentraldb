//! The bridge's move (NOC-476; RFC 0016, "The SDK call and its notice"),
//! as the module docs of [`super`] list it:
//!
//! - `space.move` `{"space": id, "objects": [{"space": id, "collection":
//!   text, "id": id}], "destination": id}`: moves the objects with
//!   [`Space::move_objects`](crate::Space::move_objects). Answers
//!   `{"notice": notice, "ids": [id], "clearedLinks": u64, "conflicts":
//!   [{"id": id, "field": text}]}`, the ids in the order of `objects`.
//!
//! A `get` of a trace answers `"$moved": {"space": id}` beside `$id`, with
//! no field set (`values::read`).

use ncdb_core::cbor::Value;

use super::{Failed, entries, get, invalid, members, object_id, space_id, text};
use crate::db::Db;
use crate::error::{Error, ErrorCode};
use crate::object::Object;

/// `space.move`: each object is read first, so that one the database does
/// not hold is `notFound`, as the Rust SDK has it.
pub(super) async fn move_objects(db: &Db, args: &Value) -> Result<Value, Failed> {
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
