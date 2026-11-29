//! The bridge's calls of `space.references` (RFC 0018, "An end that
//! moves"; Carsten, 2026-11-29, NOC-622 Q2 A, Q3):
//!
//! - `references.throughTraces` `{"space": id}` answers `[{"collection":
//!   text, "id": id, "field": text, "now": {"space": id, "id": id}}]`, each
//!   reference of the space this member reads through a trace.
//! - `references.follow` `{"space": id, "stale": [entry]}` writes the
//!   listed references, each entry as `references.throughTraces` answers
//!   it, and answers `{"change": id, "ids": [id]}` as `write` does: the ids
//!   of the edges that replace the ones whose ends it followed.

use std::str::FromStr;

use ncdb_core::cbor::Value;

use super::{Failed, entries, get, invalid, object_id, space_id, text};
use crate::db::Db;
use crate::id::SpaceId;
use crate::references::StaleReference;
use crate::value::Reference;

/// `references.throughTraces`.
pub(super) async fn through_traces(db: &Db, args: &Value) -> Result<Value, Failed> {
    let space = db.spaces().get(space_id(args)?).await?;
    let stale = space.references().through_traces().await?;
    Ok(Value::Array(stale.iter().map(entry).collect()))
}

/// `references.follow`.
pub(super) async fn follow(db: &Db, args: &Value) -> Result<Value, Failed> {
    let space = db.spaces().get(space_id(args)?).await?;
    let Some(Value::Array(listed)) = get(args, "stale") else {
        return Err(invalid(crate::texts::bridge::STALE_IS_ALIST));
    };
    let stale = listed.iter().map(parsed).collect::<Result<Vec<_>, _>>()?;
    let written = space.references().follow(&stale).await?;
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

fn entry(stale: &StaleReference) -> Value {
    entries([
        ("collection", Value::Text(stale.collection.clone())),
        ("id", Value::Text(stale.id.to_string())),
        ("field", Value::Text(stale.field.clone())),
        (
            "now",
            entries([
                ("space", Value::Text(stale.now.space.to_string())),
                ("id", Value::Text(stale.now.id.to_string())),
            ]),
        ),
    ])
}

/// An entry as `references.throughTraces` answers it.
fn parsed(value: &Value) -> Result<StaleReference, Failed> {
    let shape = || invalid(crate::texts::bridge::STALE_IS_ALIST);
    let now = get(value, "now").ok_or_else(shape)?;
    let space = SpaceId::from_str(text(now, "space").map_err(|_| shape())?)
        .map_err(|_| invalid(crate::texts::bridge::NOT_ASPACE_ID))?;
    Ok(StaleReference {
        collection: text(value, "collection").map_err(|_| shape())?.to_owned(),
        id: object_id(value, "id")?,
        field: text(value, "field").map_err(|_| shape())?.to_owned(),
        now: Reference::new(space, object_id(now, "id")?),
    })
}
