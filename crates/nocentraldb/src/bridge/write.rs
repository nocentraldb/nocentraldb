//! `write`: the ops of one change (RFC 0009, "Writing").

use super::values::fields;
use super::{Failed, entries, get, invalid, object_id, space_id, text};
use crate::db::Db;
use ncdb_core::cbor::{Key, Value};

/// `{"space": id, "ops": [op]}`, written as one change. Each op's tree is
/// dropped once read, and the transaction takes the values read: the
/// records are held whole once at a time, not three times (NOC-422).
pub(super) async fn write(
    db: &Db,
    args: Value,
    files: &super::files::Issued,
) -> Result<Value, Failed> {
    let space = db.spaces().get(space_id(&args)?).await?;
    let model = db.lock().model.clone();
    let Value::Map(mut args) = args else {
        unreachable!("space_id read a map");
    };
    let Some(Value::Array(ops)) = args.remove(&Key::Text("ops".into())) else {
        return Err(invalid(crate::texts::bridge::WRITE_TAKES_OPS));
    };
    let mut parsed = Vec::with_capacity(ops.len());
    for op in ops {
        let op = &op;
        let collection = text(op, "collection")?.to_owned();
        let values = match get(op, "values") {
            Some(Value::Map(map)) => fields(&model, &collection, map, (db, files))?,
            None => Vec::new(),
            Some(_) => return Err(invalid(crate::texts::bridge::VALUES_IS_AMAP)),
        };
        let kind = text(op, "op")?;
        let id = match (kind, get(op, "id")) {
            ("create", None) => None,
            ("create" | "update" | "delete" | "restore", _) => Some(object_id(op, "id")?),
            (other, _) => return Err(invalid(crate::texts::bridge::no_such_op(other))),
        };
        parsed.push((kind.to_owned(), collection, id, values));
    }
    // The stored files these updates replace or clear stay nameable in
    // this session, for an undo that writes one back.
    for (kind, collection, id, values) in &parsed {
        let (Some(id), "update") = (id, kind.as_str()) else {
            continue;
        };
        let stored = |name: &String| {
            matches!(
                model.field(collection, name),
                Some(ncdb_core::view::Field::Basic(
                    ncdb_core::basic::BasicValue {
                        kind: ncdb_core::basic::Kind::StoredFile,
                    }
                ))
            )
        };
        if !values.iter().any(|(name, _)| stored(name)) {
            continue;
        }
        if let Some(object) = space.get(collection, *id).await? {
            for (name, _) in values.iter().filter(|(name, _)| stored(name)) {
                if let Some(Some(value)) = object.fields().get(name)
                    && let crate::value::Repr::StoredFile(file) = &value.0
                {
                    files.added(file);
                }
            }
        }
    }
    let written = space
        .write(|tx| {
            for (kind, collection, id, values) in parsed {
                let collection = collection.as_str();
                let values = values
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.clone()));
                match (kind.as_str(), id) {
                    ("create", Some(id)) => {
                        tx.create_at(collection, id.0, values)?;
                    }
                    ("create", None) => {
                        tx.create(collection, values)?;
                    }
                    ("update", Some(id)) => tx.update(collection, id, values)?,
                    ("restore", Some(id)) => tx.restore(collection, id)?,
                    (_, Some(id)) => tx.delete(collection, id)?,
                    _ => unreachable!("parsed above"),
                }
            }
            Ok(())
        })
        .await?;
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
