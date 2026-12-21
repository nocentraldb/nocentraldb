//! An object as a read returns it (RFC 0009, "Get by id"): its id, its
//! space, whether it is deleted, and its fields by name. Its `Debug` output
//! shows the ids and the names of the set fields, never a value.

use std::collections::BTreeMap;

use ncdb_core::basic::Kind;
use ncdb_core::cbor;
use ncdb_core::field::FieldType;
use ncdb_core::ids::{ObjectId as CoreObjectId, SpaceId as CoreSpaceId};
use ncdb_core::set;
use ncdb_core::view::{Field, FieldState, Row};

use ncdb_core::personal::{self, Place, Sealed};

use crate::db::{Inner, SpaceState};
use crate::error::{Error, ErrorCode, storage};
use crate::id::{ObjectId, SpaceId};
use crate::stored_file::Holder;
use crate::value::{Repr, Value};

/// One object read from the view.
#[derive(Clone, PartialEq)]
pub struct Object {
    id: ObjectId,
    space: SpaceId,
    /// Its collection, which an ad-hoc space's copy reads its source by.
    collection: String,
    deleted: bool,
    /// The space it moved to, when this copy holds it as the trace of a
    /// move (RFC 0016, "What the members of the old space keep").
    moved_to: Option<SpaceId>,
    /// Every field of the collection, with its value when it is set.
    fields: BTreeMap<String, Option<Value>>,
    /// The fields that hold a choice option the reader's lock does not
    /// list, each with its value as the bridge shows it: the option kept
    /// as written (RFC 0005, "What old clients do", point 3; NOC-940).
    unknown: BTreeMap<String, Value>,
    /// The person id of `$person`, when the object is a person (RFC 0005,
    /// "Identifying the person").
    person: Option<[u8; 16]>,
    /// The names of its personal fields whose person is erased.
    erased: Vec<String>,
    /// For an object of a page through a reference, the target of each
    /// reference the index reads through, by the reference's name (RFC
    /// 0018, "The form"; NOC-643); empty for an object read any other way.
    targets: BTreeMap<String, Object>,
}

impl std::fmt::Debug for Object {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let set: Vec<&String> = self
            .fields
            .iter()
            .filter_map(|(name, value)| value.as_ref().map(|_| name))
            .collect();
        f.debug_struct("Object")
            .field("id", &self.id)
            .field("space", &self.space)
            .field("deleted", &self.deleted)
            .field("moved_to", &self.moved_to)
            .field("set", &set)
            .field("targets", &self.targets.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Object {
    /// Every field of the collection, with its value when it is set; for
    /// the TypeScript SDK's bridge (NOC-176) and an ad-hoc space's copies.
    pub(crate) fn fields(&self) -> &BTreeMap<String, Option<Value>> {
        &self.fields
    }

    /// The fields that hold a choice option the reader's lock does not
    /// list, each with the option kept as written beside the known values,
    /// for the TypeScript SDK's bridge, which reads it as `nc.Unknown`
    /// (RFC 0005, "Types for the app"), as [`Object::get`] reads it as a
    /// [`crate::Choice`].
    #[cfg(any(test, feature = "bridge"))]
    pub(crate) fn unknown(&self) -> &BTreeMap<String, Value> {
        &self.unknown
    }

    /// The target of the reference field `reference`, as a read of it in
    /// its own space gives it, when this object comes from a page of an
    /// index that reads through that reference (RFC 0018, "An index
    /// through a reference, with fields of the referenced object"). `None`
    /// for any other reference, and for an object read by id, through
    /// another index or in a subscription to another index. A target that
    /// does not resolve keeps its object out of such a page, so every
    /// object of one names each target its index reads through.
    pub fn target(&self, reference: &str) -> Option<&Object> {
        self.targets.get(reference)
    }

    /// The targets this object was read with, by reference.
    #[cfg(any(test, feature = "bridge"))]
    pub(crate) fn targets(&self) -> &BTreeMap<String, Object> {
        &self.targets
    }

    /// This object with the targets of a page through a reference.
    pub(crate) fn with_targets(self, targets: BTreeMap<String, Object>) -> Object {
        Object { targets, ..self }
    }

    /// The object id.
    pub fn id(&self) -> ObjectId {
        self.id
    }

    /// The space id.
    pub fn space(&self) -> SpaceId {
        self.space
    }

    /// Whether the object is deleted.
    pub fn deleted(&self) -> bool {
        self.deleted
    }

    /// The space the object moved to, when this space keeps only its
    /// trace: it then shows no fields, and lives on in that space (RFC
    /// 0016, "The SDK call and its notice": `$moved`).
    pub fn moved_to(&self) -> Option<SpaceId> {
        self.moved_to
    }

    /// The value of the field `name`, as `T`, or `None` when the field is
    /// unset. A field the collection does not have fails with `NotFound`,
    /// a value that is no `T` with `InvalidValue`. A choice that holds an
    /// option the reader's lock does not list reads as
    /// `Choice::Unknown` as a [`crate::Choice`], and as unset as a `&str`;
    /// a set of choices holds it among its elements as a `Vec<Choice>`,
    /// and leaves it out as a `&[Value]` (NOC-943).
    pub fn get<'a, T>(&'a self, name: &str) -> Result<Option<T>, Error>
    where
        T: TryFrom<&'a Value, Error = Error>,
    {
        match self.fields.get(name) {
            None => Err(Error::new(
                ErrorCode::NotFound,
                crate::texts::error::no_such_field_of_object(name),
            )),
            Some(known) => {
                // A choice, or a set of choices, that holds an option the
                // lock does not list reads as it was written where `T`
                // reads such an option, as `Choice` does, and otherwise as
                // its known values (NOC-943).
                let unknown = self.unknown.get(name).map(T::try_from);
                if let Some(Ok(read)) = unknown {
                    return Ok(Some(read));
                }
                known.as_ref().map(T::try_from).transpose()
            }
        }
    }

    /// The names of the object's personal fields whose person is erased,
    /// provisionally or for good: each reads as unset (RFC 0009, "How a
    /// personal field reads"; `$erased` in TypeScript). A field whose key
    /// this device does not hold yet reads as unset too, but is not named.
    pub fn erased(&self) -> &[String] {
        &self.erased
    }

    /// The object's collection.
    pub(crate) fn collection(&self) -> &str {
        &self.collection
    }

    /// The person id of the object, when it is a person.
    pub(crate) fn person_id(&self) -> Option<[u8; 16]> {
        self.person
    }

    /// The document of the rich-text field `name` of this object, as the
    /// copy of its space holds it: empty for a field nobody wrote. A move
    /// and an ad-hoc copy re-create it in the other space (NOC-539).
    #[cfg(ncdb_rich_text)]
    pub(crate) fn rich_text_document(&self, inner: &Inner, name: &str) -> Result<Vec<u8>, Error> {
        let row = inner
            .view
            .get(self.space.0, &self.collection, self.id.0)
            .map_err(storage)?;
        Ok(match row.and_then(|mut row| row.fields.remove(name)) {
            Some(FieldState::RichText(state)) => state.document().to_vec(),
            _ => Vec::new(),
        })
    }

    /// Reads `object` of `collection` in `space` from the view, or `None`
    /// when the copy holds no create of it in that collection.
    pub(crate) fn read(
        inner: &Inner,
        space: CoreSpaceId,
        collection: &str,
        object: CoreObjectId,
    ) -> Result<Option<Object>, Error> {
        let Some(row) = inner.view.get(space, collection, object).map_err(storage)? else {
            return Ok(None);
        };
        let in_collection = row.object.collection().value.map(|entry| entry.value)
            == Some(cbor::Value::Text(collection.to_owned()));
        if !in_collection {
            return Ok(None);
        }
        let model = &inner.model.collections[collection];
        let state = inner.spaces.get(&space);
        let mut erased = Vec::new();
        let unknown = model
            .iter()
            .filter(|(name, _)| inner.model.person(collection, name).is_none())
            .filter_map(|(name, field)| Some((name.clone(), unknown_option(field, &row, name)?)))
            .collect();
        let fields = model
            .iter()
            .filter(|(name, _)| !name.starts_with('$'))
            .map(|(name, field)| {
                if inner.model.person(collection, name).is_none() {
                    return (
                        name.clone(),
                        value(field, &row, name, Holder::of(inner, space)),
                    );
                }
                let place = Place {
                    space,
                    object,
                    person_key: [0; 16],
                    collection,
                    field: name,
                };
                let read = personal_value(field, &row, place, state, Holder::of(inner, space));
                if let Personal::Erased = read {
                    erased.push(name.clone());
                }
                let value = match read {
                    Personal::Value(value) => value,
                    Personal::Erased => None,
                };
                (name.clone(), value)
            })
            .chain(unregistered(&inner.model, collection))
            .collect();
        let person = crate::personal::held_person(&inner.view, space, collection, object)?
            .map(|person| person.person);
        Ok(Some(Object {
            id: ObjectId(object),
            space: SpaceId(space),
            collection: collection.to_owned(),
            deleted: row.object.is_deleted(),
            moved_to: row.object.moved_to().map(SpaceId),
            fields,
            unknown,
            person,
            erased,
            targets: BTreeMap::new(),
        }))
    }
}

/// The read value of the field `name` of `row`: the winning write, when
/// the reader's schema allows it.
pub(crate) fn value(field: &Field, row: &Row, name: &str, holder: Holder) -> Option<Value> {
    let state = row.fields.get(name)?;
    match (field, state) {
        (Field::Basic(basic), FieldState::Basic(state)) => {
            let entry = basic.read(state).value.filter(|entry| entry.known)?;
            Value::from_basic(&basic.kind, &entry.value, holder).map(|value| value.by(entry.author))
        }
        (Field::Link(link), FieldState::Basic(state)) => {
            let entry = link.read(state).value.filter(|entry| entry.known)?;
            Value::from_cbor(&entry.value, true)
        }
        (Field::Ref(reference), FieldState::Basic(state)) => {
            let entry = reference.read(state).value.filter(|entry| entry.known)?;
            Value::from_reference(&entry.value)
        }
        (Field::Set(set), FieldState::Set(state)) => Some(list(set.read(state), false)),
        (Field::Links(links), FieldState::Set(state)) => Some(list(links.read(state), true)),
        (Field::Plugin(plugin), FieldState::Plugin(state)) => plugin.read(state).map(Value::from),
        #[cfg(ncdb_rich_text)]
        (Field::RichText(_), FieldState::RichText(state)) => {
            crate::rich_text_field::RichText::read(state)
                .map(crate::rich_text_field::RichText::value)
        }
        _ => None,
    }
}

/// The value of the choice, or the set of choices, `name` of `row` when it
/// holds an option the reader's lock does not list: the winning write's
/// option, or the set's elements with each such option among the known
/// ones, in the order of their canonical bytes. `None` when every option
/// it holds is listed, and for a field of any other kind.
fn unknown_option(field: &Field, row: &Row, name: &str) -> Option<Value> {
    let as_written = |value: &cbor::Value| match value {
        cbor::Value::Text(option) => Some(Value(Repr::Unknown(option.clone()))),
        _ => None,
    };
    match (field, row.fields.get(name)?) {
        (Field::Basic(basic), FieldState::Basic(state))
            if matches!(basic.kind, Kind::Choice(_)) =>
        {
            let entry = basic.read(state).value.filter(|entry| !entry.known)?;
            as_written(&entry.value)
        }
        (Field::Set(set), FieldState::Set(state)) if matches!(set.kind, Kind::Choice(_)) => {
            let read = set.read(state);
            if read.elements.iter().all(|element| element.known) {
                return None;
            }
            let elements = read
                .elements
                .iter()
                .filter_map(|element| match element.known {
                    true => Value::from_cbor(&element.value, false),
                    false => as_written(&element.value),
                });
            Some(Value(Repr::List(elements.collect())))
        }
        _ => None,
    }
}

/// The plugin fields of `collection` whose type no plugin implements: each
/// reads as unset (RFC 0011, "A type that is not registered").
fn unregistered<'a>(
    model: &'a ncdb_core::view::Model,
    collection: &str,
) -> impl Iterator<Item = (String, Option<Value>)> + 'a {
    let fields = model.unregistered.get(collection).into_iter().flatten();
    fields.map(|(name, _)| (name.clone(), None))
}

/// What a personal field reads.
enum Personal {
    /// Its value, or `None`: unset, cleared, its key not held yet, or a
    /// value that does not open.
    Value(Option<Value>),
    /// Its person is erased.
    Erased,
}

/// The read value of the personal field at `place` of `row`: the winning
/// write opened with the person key it names, which `state` holds (RFC
/// 0009, "How a personal field reads").
fn personal_value(
    field: &Field,
    row: &Row,
    mut place: Place<'_>,
    state: Option<&SpaceState>,
    holder: Holder,
) -> Personal {
    let (Field::Basic(basic), Some(FieldState::Basic(written))) =
        (field, row.fields.get(place.field))
    else {
        return Personal::Value(None);
    };
    let Some((sealed, author)) = basic
        .read(written)
        .value
        .and_then(|entry| Some((Sealed::from_value(&entry.value)?, entry.author)))
    else {
        return Personal::Value(None);
    };
    let Some(state) = state else {
        return Personal::Value(None);
    };
    let resolved = state.checks.resolved();
    if resolved
        .person_key(sealed.person_key)
        .is_some_and(|key| key.erased())
    {
        return Personal::Erased;
    }
    let Some(key) = state.person_keys.get(&sealed.person_key) else {
        return Personal::Value(None);
    };
    place.person_key = sealed.person_key;
    let value = personal::open(key, &place, &sealed.bytes)
        .ok()
        .filter(|value| basic.kind.allows(value))
        .and_then(|value| Value::from_basic(&basic.kind, &value, holder))
        .map(|value| value.by(author));
    Personal::Value(value)
}

/// The elements of a set or of many links, in the order of their canonical
/// bytes. An element the reader's schema does not allow is left out.
fn list(read: set::Read, ids: bool) -> Value {
    let elements = read
        .elements
        .iter()
        .filter(|element| element.known)
        .filter_map(|element| Value::from_cbor(&element.value, ids))
        .collect();
    Value(Repr::List(elements))
}
