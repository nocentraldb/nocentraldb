//! Field values between the bridge's protocol and the SDK's [`Value`]
//! (RFC 0009, "Field operations per field type"): what a write's `values`
//! mean by the field's type in the lock, and how a read field answers.

use std::collections::BTreeMap;
use std::str::FromStr;

use ncdb_core::basic::{BasicValue, Kind};
use ncdb_core::cbor::{Key, Value};
use ncdb_core::set::Set;
use ncdb_core::view::{Field as ModelField, Model};

use super::files::Issued;
use super::{Failed, entries, invalid};
use crate::date::{Date, Timestamp};
use crate::id::{ObjectId, SpaceId};
use crate::inline_file::InlineFile;
use crate::object::Object;
use crate::value::{Reference, Repr, Value as Field};

/// The values of a create or an update of `collection`, by field name, as
/// the field's type reads them ([`typed`]).
pub(super) fn fields(
    model: &Model,
    collection: &str,
    map: &BTreeMap<Key, Value>,
    files: (&crate::db::Db, &Issued),
) -> Result<Vec<(String, Field)>, Failed> {
    map.iter()
        .map(|(key, value)| match key {
            Key::Text(name) => Ok((
                name.clone(),
                typed(model, collection, name, value, Some(files))?,
            )),
            Key::Unsigned(_) => Err(invalid(crate::texts::bridge::FIELD_NAME_IS_TEXT)),
        })
        .collect()
}

/// The values of a query's equality prefix on the index `index` of
/// `collection`, each as its index field's type reads it ([`typed`]), as a
/// write reads them (NOC-423). A value past the index's fields, or of an
/// index the model does not declare, is read by its form alone; the query
/// refuses it.
pub(super) fn equal(
    model: &Model,
    collection: &str,
    index: &str,
    items: &[Value],
) -> Result<Vec<Field>, Failed> {
    let keys = model
        .index(collection, index)
        .map_or(&[][..], |index| &index.keys[..]);
    items
        .iter()
        .enumerate()
        .map(|(at, value)| match keys.get(at) {
            Some((name, _)) => typed(model, collection, name, value, None),
            None => field(value),
        })
        .collect()
}

/// A value of the field `name` of `collection`, as the field's type reads
/// it. A whole number for a float field, or for an element of a set of
/// floats, is that float: canonical CBOR writes 2.0 as the integer 2. An
/// object id for a link, or for an element of many links, arrives as its
/// 32 hex digits and is that object id (NOC-353); a link also takes
/// `{ space, id }` (RFC 0018). A reference arrives as `{ space, id }`, as a
/// read gives it (NOC-354). A day arrives as its
/// `"YYYY-MM-DD"` text, a point in time as its milliseconds (RFC 0005,
/// "Days and points in time"). A rich-text field takes
/// `{"$markdown": text}`, a first document from that Markdown (RFC 0013,
/// "The first content"), which the core reads into a document as it does
/// for `RichText::from_markdown`, and `{"$edit": ...}`, an agent's
/// anchored edits as `super::rich_text::edit` reads them. A stored file
/// arrives as the bridge gave it out, and is the file `files` holds under
/// it ([`Issued::take`]); without `files`, as in a query, it is refused.
fn typed(
    model: &Model,
    collection: &str,
    name: &str,
    value: &Value,
    files: Option<(&crate::db::Db, &Issued)>,
) -> Result<Field, Failed> {
    let kind = model.field(collection, name);
    match (kind, value) {
        #[cfg(ncdb_rich_text)]
        (Some(ModelField::RichText(_)), Value::Map(map)) => {
            if let (1, Some(Value::Text(markdown))) =
                (map.len(), map.get(&Key::Text("$markdown".into())))
            {
                return Ok(crate::RichText::from_markdown(markdown.as_str()));
            }
            if let (1, Some(edit)) = (map.len(), map.get(&Key::Text("$edit".into()))) {
                return super::rich_text::edit(edit);
            }
        }
        (Some(ModelField::Ref(_)), _) => return as_reference(value),
        // A field written nc.ref that the lock keeps as a link (RFC 0018,
        // "Existing link fields read as references"); the SDK refuses a
        // space other than the object's own.
        (Some(ModelField::Link(_)), Value::Map(_)) => return as_reference(value),
        (Some(ModelField::Basic(BasicValue { kind: Kind::Date })), _) => return as_day(value),
        (
            Some(ModelField::Basic(BasicValue {
                kind: Kind::Timestamp,
            })),
            _,
        ) => return as_point(value),
        (
            Some(ModelField::Basic(BasicValue {
                kind: Kind::InlineFile,
            })),
            _,
        ) => return as_inline_file(value),
        (
            Some(ModelField::Basic(BasicValue {
                kind: Kind::StoredFile,
            })),
            _,
        ) => {
            return match (value, files) {
                (Value::Null, _) => Ok(Field::clear()),
                (Value::Map(_), Some((db, files))) => Ok(Field::from(files.take(db, value)?)),
                _ => Err(invalid(crate::texts::bridge::NOT_ASTORED_FILE)),
            };
        }
        _ => {}
    }
    let value = field(value)?;
    Ok(match kind {
        Some(ModelField::Basic(BasicValue { kind: Kind::Float }))
        | Some(ModelField::Set(Set { kind: Kind::Float })) => as_float(value),
        Some(ModelField::Link(_) | ModelField::Links(_)) => as_link(value)?,
        _ => value,
    })
}

/// `value` with each integer in it as a float.
fn as_float(value: Field) -> Field {
    let floats = |items: Vec<Field>| items.into_iter().map(as_float).collect();
    Field(match value.0 {
        Repr::Integer(n) => Repr::Float(n as f64),
        Repr::Add(items) => Repr::Add(floats(items)),
        Repr::Remove(items) => Repr::Remove(floats(items)),
        other => other,
    })
}

/// `value` with each text in it as the object id it spells; a text that
/// spells none is `invalidValue`.
fn as_link(value: Field) -> Result<Field, Failed> {
    let ids = |items: Vec<Field>| {
        items
            .into_iter()
            .map(as_link)
            .collect::<Result<Vec<_>, _>>()
    };
    Ok(Field(match value.0 {
        Repr::Text(text) => Repr::Id(
            ObjectId::from_str(&text)
                .map_err(|_| invalid(crate::texts::bridge::NOT_AN_OBJECT_ID))?,
        ),
        Repr::Add(items) => Repr::Add(ids(items)?),
        Repr::Remove(items) => Repr::Remove(ids(items)?),
        other => other,
    }))
}

/// The reference `{ space, id }` names, or the clear `null` asks for; any
/// other value is `invalidValue`.
fn as_reference(value: &Value) -> Result<Field, Failed> {
    let not_one = || invalid(crate::texts::bridge::NOT_AREFERENCE);
    let (space, id) = match value {
        Value::Null => return Ok(Field::clear()),
        Value::Map(map) if map.len() == 2 => (
            map.get(&Key::Text("space".into())),
            map.get(&Key::Text("id".into())),
        ),
        _ => return Err(not_one()),
    };
    match (space, id) {
        (Some(Value::Text(space)), Some(Value::Text(id))) => Ok(Field::from(Reference::new(
            SpaceId::from_str(space).map_err(|_| not_one())?,
            ObjectId::from_str(id).map_err(|_| not_one())?,
        ))),
        _ => Err(not_one()),
    }
}

/// The day a `"YYYY-MM-DD"` text names, or the clear `null` asks for; any
/// other value is `invalidValue`.
fn as_day(value: &Value) -> Result<Field, Failed> {
    let not_one = || invalid(crate::texts::error::NOT_ADAY);
    match value {
        Value::Null => Ok(Field::clear()),
        Value::Text(text) => Ok(Field::from(Date::from_str(text).map_err(|_| not_one())?)),
        _ => Err(not_one()),
    }
}

/// The point in time an integer of milliseconds names, or the clear `null`
/// asks for; any other value is `invalidValue`.
fn as_point(value: &Value) -> Result<Field, Failed> {
    let not_one = || invalid(crate::texts::error::NOT_ATIMESTAMP);
    let millis = match value {
        Value::Null => return Ok(Field::clear()),
        Value::Unsigned(n) => i64::try_from(*n).map_err(|_| not_one())?,
        Value::Negative(n) => -1 - i64::try_from(*n).map_err(|_| not_one())?,
        _ => return Err(not_one()),
    };
    Ok(Field::from(
        Timestamp::from_millis(millis).map_err(|_| not_one())?,
    ))
}

/// The media type of an inline file whose app gives none (RFC 0022, "The
/// inline file").
const DEFAULT_MEDIA_TYPE: &str = "application/octet-stream";

/// The inline file `{ bytes, name, type }` names, `type`
/// "application/octet-stream" when left out (RFC 0022, "The inline file"),
/// or the clear `null` asks for; any other value is `invalidValue`. Its
/// size is checked where every write checks it, as `fileTooLarge`.
fn as_inline_file(value: &Value) -> Result<Field, Failed> {
    let not_one = || invalid(crate::texts::bridge::NOT_AN_INLINE_FILE);
    let map = match value {
        Value::Null => return Ok(Field::clear()),
        Value::Map(map) => map,
        _ => return Err(not_one()),
    };
    let (mut bytes, mut name, mut media_type) = (None, None, None);
    for (key, value) in map {
        match (key, value) {
            (Key::Text(key), Value::Bytes(b)) if key == "bytes" => bytes = Some(b.clone()),
            (Key::Text(key), Value::Text(n)) if key == "name" => name = Some(n.clone()),
            (Key::Text(key), Value::Text(t)) if key == "type" => media_type = Some(t.clone()),
            _ => return Err(not_one()),
        }
    }
    Ok(Field(Repr::InlineFile(InlineFile {
        bytes: bytes.ok_or_else(not_one)?,
        name,
        media_type: media_type.unwrap_or_else(|| DEFAULT_MEDIA_TYPE.to_owned()),
    })))
}

/// A value to write, from its protocol form.
fn field(value: &Value) -> Result<Field, Failed> {
    Ok(match value {
        Value::Text(text) => Field::from(text.as_str()),
        Value::Unsigned(n) => Field::from(
            i64::try_from(*n).map_err(|_| invalid(crate::texts::bridge::NUMBER_TOO_LARGE))?,
        ),
        Value::Negative(n) => {
            let n =
                i64::try_from(*n).map_err(|_| invalid(crate::texts::bridge::NUMBER_TOO_SMALL))?;
            Field::from(-1 - n)
        }
        Value::Float(f) => Field::from(*f),
        Value::Bool(b) => Field::from(*b),
        Value::Map(map) => {
            let one = |key: &str| map.get(&Key::Text(key.into()));
            match (map.len(), one("$add"), one("$remove")) {
                (1, Some(Value::Array(items)), None) => Field(Repr::Add(elements(items)?)),
                (1, None, Some(Value::Array(items))) => Field(Repr::Remove(elements(items)?)),
                _ => return Err(invalid(crate::texts::bridge::NOT_AN_ELEMENTS_OP)),
            }
        }
        // `null` clears a basic field or a link (RFC 0009, "Field operations
        // per field type"; Carsten, 2026-11-12, NOC-277); the SDK refuses it
        // for a set or many links.
        Value::Null => Field::clear(),
        _ => return Err(invalid(crate::texts::bridge::NOT_AFIELD_VALUE)),
    })
}

fn elements(items: &[Value]) -> Result<Vec<Field>, Failed> {
    items.iter().map(field).collect()
}

/// The protocol form of a value read from a field; a stored file as
/// `files` gives it out.
pub(super) fn value_of(field: &Field, files: &Issued) -> Value {
    match &field.0 {
        Repr::Text(text) => Value::Text(text.clone()),
        Repr::Integer(n) if *n >= 0 => Value::Unsigned(*n as u64),
        Repr::Integer(n) => Value::Negative((-1 - *n) as u64),
        Repr::Float(f) => Value::Float(*f),
        Repr::Boolean(b) => Value::Bool(*b),
        Repr::Date(day) => Value::Text(day.to_string()),
        Repr::Timestamp(point) => match point.as_millis() {
            n if n >= 0 => Value::Unsigned(n.unsigned_abs()),
            n => Value::Negative((-1 - n).unsigned_abs()),
        },
        Repr::InlineFile(file) => {
            let mut read = vec![
                ("bytes", Value::Bytes(file.bytes.clone())),
                ("size", Value::Unsigned(file.size())),
                ("type", Value::Text(file.media_type.clone())),
            ];
            if let Some(name) = &file.name {
                read.push(("name", Value::Text(name.clone())));
            }
            entries(read)
        }
        Repr::StoredFile(file) => files.give(file),
        Repr::Id(id) => Value::Text(id.to_string()),
        Repr::Ref(reference) => entries([
            ("space", Value::Text(reference.space.to_string())),
            ("id", Value::Text(reference.id.to_string())),
        ]),
        Repr::List(items) | Repr::Add(items) | Repr::Remove(items) => {
            Value::Array(items.iter().map(|item| value_of(item, files)).collect())
        }
        // A plugin field's data passes through as its own CBOR value; how
        // the TypeScript SDK shows it comes with plugin fields there.
        Repr::Data(data) => data.to_value().unwrap_or(Value::Null),
        // A read never holds a clear; an unset field reads null.
        Repr::Clear => Value::Null,
        // An option the lock does not list reads as `nc.Unknown`.
        Repr::Unknown(option) => entries([("unknown", Value::Text(option.clone()))]),
        // Nor a rich-text update, which only a binding writes.
        #[cfg(ncdb_rich_text)]
        Repr::RichText(_) => Value::Null,
        // A rich-text field's document reads as its Markdown (RFC 0013,
        // "Reading"); one nothing was written to reads unset, as above.
        #[cfg(ncdb_rich_text)]
        Repr::RichTextRead(read) => Value::Text(read.markdown().to_owned()),
        // Nor a first document from Markdown or an anchored edit, which
        // only a write holds.
        #[cfg(ncdb_rich_text)]
        Repr::Markdown(_) | Repr::Anchored(_) => Value::Null,
    }
}

/// The items of a page as `find` answers them: each as `get` answers it,
/// and for an index through a reference with `$targets`, each target it
/// reads through by its reference's name, as its collection and the
/// object as `get` answers it (RFC 0018, "The form").
pub(super) fn items(
    page: &crate::Page,
    targets: &[crate::query::Targets],
    files: &Issued,
) -> Vec<Value> {
    page.items
        .iter()
        .enumerate()
        .map(|(at, object)| {
            let mut item = read(object, files);
            if let (Some(targets), Value::Map(map)) = (targets.get(at), &mut item) {
                let targets = targets
                    .iter()
                    .map(|(reference, collection, target)| {
                        let target = entries([
                            ("collection", Value::Text(collection.clone())),
                            ("object", read(target, files)),
                        ]);
                        (Key::Text(reference.clone()), target)
                    })
                    .collect();
                map.insert(Key::Text("$targets".into()), Value::Map(targets));
            }
            item
        })
        .collect()
}

/// An object as `get` answers it.
pub(super) fn read(object: &Object, files: &Issued) -> Value {
    let fields = object
        .fields()
        .iter()
        .map(|(name, value)| {
            let value = object.unknown().get(name).or(value.as_ref());
            let value = value.map_or(Value::Null, |value| value_of(value, files));
            (Key::Text(name.clone()), value)
        })
        .collect();
    let mut read = vec![
        ("$id", Value::Text(object.id().to_string())),
        ("$space", Value::Text(object.space().to_string())),
        ("$deleted", Value::Bool(object.deleted())),
        ("fields", Value::Map(fields)),
    ];
    // A trace names the space its object moved to (RFC 0016, "The SDK
    // call and its notice").
    if let Some(to) = object.moved_to() {
        read.push(("$moved", entries([("space", Value::Text(to.to_string()))])));
    }
    entries(read)
}
