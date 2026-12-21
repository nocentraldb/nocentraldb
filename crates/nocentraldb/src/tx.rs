//! A transaction (RFC 0009, "One write, one change"): the writes an app
//! records in one [`crate::Space::write`] call, and the operations of RFC
//! 0004 they become in the change. An operation cannot name another of its
//! own change, so the change carries the net effect: a field written twice
//! keeps its last value, and an element added and removed keeps its last
//! action.

use std::collections::BTreeMap;

use ncdb_core::basic::{BasicValue, Kind};
use ncdb_core::cbor;
use ncdb_core::change::Operation;
use ncdb_core::field::FieldType;
use ncdb_core::field_op;
use ncdb_core::ids::{MemberId, ObjectId as CoreObjectId, SpaceId as CoreSpaceId};
use ncdb_core::model_lock::Person as Whom;
use ncdb_core::personal::{PERSON_FIELD, PersonField};
use ncdb_core::view::{Field, FieldState, Model, View};

use crate::encode::Site;
use crate::error::{Error, ErrorCode, storage};
use crate::id::ObjectId;
use crate::object::Object;
use crate::personal::Persons;
use crate::value::{Repr, Value};

mod edges;

/// The options of [`Transaction::create_with`] (RFC 0009, "Personal
/// fields").
#[derive(Clone, Debug, Default)]
pub struct Create {
    /// An object of the same person, read from another space: the new
    /// object keeps its person id, so an erasure of the person reaches
    /// both (RFC 0005, "Identifying the person").
    pub same_person_as: Option<Object>,
}

/// The writes recorded in one [`crate::Space::write`] call. Its `Debug`
/// output counts them and shows no value.
pub struct Transaction<'a> {
    model: &'a Model,
    records: Vec<Record>,
    /// What the view puts in front of the model's collection names: empty
    /// for the app's lock, `$` for the model the SDK ships (NOC-266).
    prefix: &'static str,
    /// The space written, which a bare object id in an edge's end names
    /// (RFC 0018, "`nc.edge`"); `None` where nothing creates an edge.
    space: Option<CoreSpaceId>,
    /// The field states each move back writes against, by object and field
    /// name, in place of the trace's, which holds none
    /// ([`Transaction::move_back`]).
    bases: BTreeMap<(CoreObjectId, String), FieldState>,
}

impl std::fmt::Debug for Transaction<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transaction")
            .field("records", &self.records.len())
            .finish()
    }
}

/// One recorded write.
enum Record {
    /// A create, with the person id of the person it is the same as.
    Create(String, CoreObjectId, Vec<(String, Value)>, Option<[u8; 16]>),
    Update(String, CoreObjectId, Vec<(String, Value)>),
    /// A delete (`true`) or a restore (`false`): delete (4) with that
    /// boolean (RFC 0004, "Creating and deleting an object").
    Delete(String, CoreObjectId, bool),
    /// A move of the object to a space, or with `None` a move back that
    /// sets the move to `null` (RFC 0016, "Formats", "Moving back, and
    /// moving again"): move (6).
    Move(String, CoreObjectId, Option<CoreSpaceId>),
    /// The space a created object came from: a set of `$movedFrom`.
    MovedFrom(String, CoreObjectId, CoreSpaceId),
    /// The create of an edge the copy or this transaction already holds:
    /// no operation, but its id is among the ids the write created (RFC
    /// 0018, "Unique per pair").
    Again(String, CoreObjectId),
}

/// What one field of one object becomes in the change.
pub(crate) enum Intent {
    /// A basic value or a link: the last value written.
    Set(Value),
    /// A set or many links: each element with whether it is added, by its
    /// last action.
    Elements(Vec<(Value, bool)>),
}

impl Intent {
    /// The first write of the field.
    fn new(value: Value) -> Intent {
        let mut intent = Intent::Elements(Vec::new());
        intent.write(value);
        intent
    }

    /// Takes in one more write of the field.
    fn write(&mut self, value: Value) {
        let (elements, add) = match value.0 {
            Repr::Add(elements) => (elements, true),
            Repr::Remove(elements) => (elements, false),
            _ => return *self = Intent::Set(value),
        };
        if let Intent::Set(_) = self {
            *self = Intent::Elements(Vec::new());
        }
        let Intent::Elements(actions) = self else {
            unreachable!("made a list of elements above");
        };
        for element in elements {
            match actions.iter_mut().find(|(e, _)| *e == element) {
                Some(action) => action.1 = add,
                None => actions.push((element, add)),
            }
        }
    }
}

impl<'a> Transaction<'a> {
    pub(crate) fn new(model: &'a Model) -> Transaction<'a> {
        Transaction {
            model,
            records: Vec::new(),
            prefix: "",
            space: None,
            bases: BTreeMap::new(),
        }
    }

    /// This transaction, writing into `space`: a bare object id in an
    /// edge's end names it.
    pub(crate) fn in_space(self, space: CoreSpaceId) -> Transaction<'a> {
        Transaction {
            space: Some(space),
            ..self
        }
    }

    /// A transaction of the model the SDK ships, whose collections the
    /// view holds under their `$` names (`crate::account`).
    pub(crate) fn reserved(model: &'a Model) -> Transaction<'a> {
        Transaction {
            prefix: ncdb_core::view::RESERVED,
            ..Transaction::new(model)
        }
    }

    /// Records the creation of an object of `collection` with the id `id`,
    /// which the caller derived: the account space's records have ids
    /// their content determines (`crate::account`), and the TypeScript
    /// SDK draws an id on the device so that its `tx.create` returns it at
    /// once (NOC-176).
    pub(crate) fn create_at<'v>(
        &mut self,
        collection: &str,
        id: CoreObjectId,
        values: impl IntoIterator<Item = (&'v str, Value)>,
    ) -> Result<(), Error> {
        let values = self.fields(collection, values)?;
        self.records
            .push(Record::Create(collection.to_owned(), id, values, None));
        Ok(())
    }

    /// Records the creation of an object in `collection` with `values`,
    /// and returns its new id: 128 random bits drawn on the device. An
    /// edge's id derives from its ends instead, so creating an edge that
    /// exists finds it again: the write then writes only the fields that
    /// differ from what the copy reads, and restores the edge when the copy
    /// holds it deleted (RFC 0018, "Unique per pair"). A create of an
    /// edge that gives no reference or object id for an end is refused with
    /// `InvalidValue`.
    pub fn create<'v>(
        &mut self,
        collection: &str,
        values: impl IntoIterator<Item = (&'v str, Value)>,
    ) -> Result<ObjectId, Error> {
        self.create_with(collection, values, Create::default())
    }

    /// Records the creation of an object as [`Transaction::create`] does,
    /// with `options`: `same_person_as` names the same person read from
    /// another space (RFC 0009, "Personal fields").
    pub fn create_with<'v>(
        &mut self,
        collection: &str,
        values: impl IntoIterator<Item = (&'v str, Value)>,
        options: Create,
    ) -> Result<ObjectId, Error> {
        let values = self.fields(collection, values)?;
        let id = crate::edge::derive(self.model, collection, &values, self.space)?
            .unwrap_or_else(CoreObjectId::random);
        let same_as = options.same_person_as.and_then(|object| object.person_id());
        self.records
            .push(Record::Create(collection.to_owned(), id, values, same_as));
        Ok(ObjectId(id))
    }

    /// Records a write of `values` to the object `id` of `collection`. The
    /// write fails with `NotFound` when the copy holds no such object and
    /// this transaction does not create it.
    pub fn update<'v>(
        &mut self,
        collection: &str,
        id: ObjectId,
        values: impl IntoIterator<Item = (&'v str, Value)>,
    ) -> Result<(), Error> {
        let values = self.fields(collection, values)?;
        crate::edge::no_end(self.model, collection, &values)?;
        self.records
            .push(Record::Update(collection.to_owned(), id.0, values));
        Ok(())
    }

    /// The stored files the transaction sets (RFC 0022, "Writing"), each
    /// with the space whose store holds it, when the SDK knows it.
    pub(crate) fn stored_files(
        &self,
    ) -> Vec<(ncdb_core::sealed_file::FileId, crate::stored_file::Holder)> {
        self.records
            .iter()
            .flat_map(|record| match record {
                Record::Create(_, _, values, _) | Record::Update(_, _, values) => values.as_slice(),
                _ => &[],
            })
            .filter_map(|(_, value)| match &value.0 {
                Repr::StoredFile(file) => Some((file.file_id(), file.holder())),
                _ => None,
            })
            .collect()
    }

    /// Whether the transaction records an agent's anchored edit of a
    /// rich-text field (RFC 0013, "An agent: anchored edits").
    #[cfg(ncdb_rich_text)]
    pub(crate) fn anchored(&self) -> bool {
        self.records.iter().any(|record| match record {
            Record::Create(_, _, values, _) | Record::Update(_, _, values) => values
                .iter()
                .any(|(_, value)| matches!(value.0, Repr::Anchored(_))),
            _ => false,
        })
    }

    /// Refuses the transaction's first anchored edit with
    /// `RichTextOtherAccount` when `other_account`, the member writing as
    /// another account than the space's creating account.
    #[cfg(ncdb_rich_text)]
    pub(crate) fn refuse_anchored_if(&self, other_account: bool) -> Result<(), Error> {
        if !other_account {
            return Ok(());
        }
        for record in &self.records {
            let (Record::Create(collection, _, values, _) | Record::Update(collection, _, values)) =
                record
            else {
                continue;
            };
            if let Some((name, _)) = values
                .iter()
                .find(|(_, value)| matches!(value.0, Repr::Anchored(_)))
            {
                return Err(Error::new(
                    ErrorCode::RichTextOtherAccount,
                    crate::texts::error::rich_text_other_account(name, collection),
                ));
            }
        }
        Ok(())
    }

    /// Replaces each anchored edit recorded with the value `update` makes
    /// of it, given its collection, object and field, and adds each field
    /// it made one for to `made`, also when a later one fails.
    #[cfg(ncdb_rich_text)]
    pub(crate) fn resolve_anchored(
        &mut self,
        made: &mut Vec<(String, CoreObjectId, String)>,
        mut update: impl FnMut(
            &str,
            CoreObjectId,
            &str,
            &crate::rich_text_agent::RichTextEdit,
        ) -> Result<Value, Error>,
    ) -> Result<(), Error> {
        for record in &mut self.records {
            let (Record::Create(collection, id, values, _)
            | Record::Update(collection, id, values)) = record
            else {
                continue;
            };
            for (name, value) in values.iter_mut() {
                if let Repr::Anchored(edit) = &value.0 {
                    *value = update(collection, *id, name, edit)?;
                    made.push((collection.clone(), *id, name.clone()));
                }
            }
        }
        Ok(())
    }

    /// Records the deletion of the object `id` of `collection`, which
    /// fails as an update does when the copy holds no such object.
    pub fn delete(&mut self, collection: &str, id: ObjectId) -> Result<(), Error> {
        self.fields(collection, [])?;
        self.records
            .push(Record::Delete(collection.to_owned(), id.0, true));
        Ok(())
    }

    /// Records the restore of the deleted object `id` of `collection`
    /// (RFC 0009, "One write, one change": delete (4) with `false`), which
    /// fails as an update does when the copy holds no such object. An
    /// object that is not deleted stays as it is.
    pub fn restore(&mut self, collection: &str, id: ObjectId) -> Result<(), Error> {
        self.fields(collection, [])?;
        self.records
            .push(Record::Delete(collection.to_owned(), id.0, false));
        Ok(())
    }

    /// Records the move of the object `id` of `collection` to `to`, which
    /// fails as an update does when the copy holds no such object, or holds
    /// it moved.
    pub(crate) fn move_to(
        &mut self,
        collection: &str,
        id: CoreObjectId,
        to: CoreSpaceId,
    ) -> Result<(), Error> {
        self.fields(collection, [])?;
        self.records
            .push(Record::Move(collection.to_owned(), id, Some(to)));
        Ok(())
    }

    /// Records that the object `id` of `collection`, which this copy holds
    /// as the trace of a move and which this transaction creates again,
    /// moved back: its move is set to `null`, which replaces every move the
    /// trace holds (RFC 0016, "Moving back, and moving again"). Its values
    /// are written against `base`, the field states the copy held when the
    /// object moved (`crate::move_back`).
    pub(crate) fn move_back(
        &mut self,
        collection: &str,
        id: CoreObjectId,
        base: BTreeMap<String, FieldState>,
    ) {
        for (name, state) in base {
            self.bases.insert((id, name), state);
        }
        self.records
            .push(Record::Move(collection.to_owned(), id, None));
    }

    /// Records that the object `id` of `collection`, which this
    /// transaction creates, came from the space `from`.
    pub(crate) fn moved_from(&mut self, collection: &str, id: CoreObjectId, from: CoreSpaceId) {
        self.records
            .push(Record::MovedFrom(collection.to_owned(), id, from));
    }

    /// The values, each for a field `collection` has.
    fn fields<'v>(
        &self,
        collection: &str,
        values: impl IntoIterator<Item = (&'v str, Value)>,
    ) -> Result<Vec<(String, Value)>, Error> {
        let fields = self.model.collections.get(collection).ok_or_else(|| {
            Error::new(
                ErrorCode::NotFound,
                crate::texts::error::no_such_collection(collection),
            )
        })?;
        values
            .into_iter()
            .map(|(name, value)| {
                if let Some((type_id, rule)) = self.model.unregistered_type(collection, name) {
                    return Err(Error::new(
                        ErrorCode::UnknownType,
                        crate::texts::error::no_plugin(name, collection, type_id, rule),
                    ));
                }
                match fields.contains_key(name) && !name.starts_with('$') {
                    true => Ok((name.to_owned(), value)),
                    false => Err(Error::new(
                        ErrorCode::NotFound,
                        crate::texts::error::no_such_field(collection, name),
                    )),
                }
            })
            .collect()
    }

    /// The operations of the change: the creates and deletes in the order
    /// the transaction recorded them, then each field written, in the order
    /// it was first written; and the ids of the objects it created. A value
    /// a field does not take is refused with `InvalidValue`. A rich-text
    /// field is written with the node names `vocabularies` gives it.
    pub(crate) fn operations(
        self,
        view: &View,
        space: CoreSpaceId,
        author: MemberId,
        persons: &mut Persons<'_>,
        vocabularies: &crate::vocabulary::Vocabularies,
    ) -> Result<(Vec<Operation>, Vec<ObjectId>), Error> {
        let prefix = self.prefix;
        let mut bases = self.bases;
        let mut operations = Vec::new();
        let mut created: Vec<(CoreObjectId, String)> = Vec::new();
        let mut same_as: BTreeMap<CoreObjectId, [u8; 16]> = BTreeMap::new();
        let mut intents: BTreeMap<(CoreObjectId, String), (String, Intent)> = BTreeMap::new();
        let mut order = Vec::new();
        for record in self.records {
            let (collection, id, values) = match record {
                Record::Create(collection, id, values, person) => {
                    operations.push(field_op::create(id, &collection));
                    created.push((id, collection.clone()));
                    if let Some(person) = person {
                        same_as.insert(id, person);
                    }
                    (collection, id, values)
                }
                Record::Update(collection, id, values) => {
                    held(view, space, &created, &collection, id, prefix)?;
                    (collection, id, values)
                }
                Record::Delete(collection, id, deleted) => {
                    let deletion = held(view, space, &created, &collection, id, prefix)?;
                    let write = BasicValue {
                        kind: Kind::Boolean,
                    }
                    .set(
                        &deletion,
                        Site::ID,
                        author,
                        Site::STAMP,
                        cbor::Value::Bool(deleted),
                    )
                    .expect("a boolean is a deletion's value");
                    operations.push(field_op::delete(id, &collection, &write));
                    continue;
                }
                Record::Move(collection, id, to) => {
                    if to.is_some() {
                        held(view, space, &created, &collection, id, prefix)?;
                    }
                    // The move replaces every live move the copy holds:
                    // the winner and each conflict.
                    let replaces = match view
                        .get(space, &format!("{prefix}{collection}"), id)
                        .map_err(storage)?
                    {
                        Some(row) => {
                            let moving = row.object.moving();
                            moving
                                .value
                                .into_iter()
                                .chain(moving.conflicts)
                                .map(|entry| entry.id)
                                .collect()
                        }
                        None => Default::default(),
                    };
                    let write = ncdb_core::basic::Write {
                        id: Site::ID,
                        author,
                        stamp: Site::STAMP,
                        value: match to {
                            Some(to) => cbor::Value::Bytes(to.0.to_vec()),
                            None => cbor::Value::Null,
                        },
                        replaces,
                    };
                    operations.push(field_op::move_object(id, &collection, &write));
                    continue;
                }
                Record::Again(collection, id) => {
                    created.push((id, collection));
                    continue;
                }
                Record::MovedFrom(collection, id, from) => {
                    let value = cbor::Value::Map(
                        [(cbor::Key::Unsigned(1), cbor::Value::Bytes(from.0.to_vec()))].into(),
                    );
                    let write = ncdb_core::basic::Write {
                        id: Site::ID,
                        author,
                        stamp: Site::STAMP,
                        value,
                        replaces: Default::default(),
                    };
                    operations.push(field_op::moved_from(id, &collection, &write));
                    continue;
                }
            };
            for (name, value) in values {
                let key = (id, name);
                match intents.get_mut(&key) {
                    Some((_, intent)) => intent.write(value),
                    None => {
                        order.push(key.clone());
                        intents.insert(key, (collection.clone(), Intent::new(value)));
                    }
                }
            }
        }
        // The person each personal value is sealed for. A clear is a plain
        // null, never sealed, so it needs no person (RFC 0004, "A personal
        // value"; Carsten, 2026-11-12, NOC-244).
        let mut sealed_for: BTreeMap<(CoreObjectId, String), [u8; 16]> = BTreeMap::new();
        for key in &order {
            let (collection, intent) = &intents[key];
            let (object, name) = key;
            let (Some(whom), Intent::Set(value)) = (self.model.person(collection, name), intent)
            else {
                continue;
            };
            if let Repr::Clear = value.0 {
                continue;
            }
            let (person, of) = match whom {
                Whom::Itself => (*object, collection.clone()),
                Whom::Link(link) => person_link(
                    self.model, view, space, &created, &intents, *object, collection, link,
                )?,
            };
            let id = persons.person_key(view, space, person, &of, same_as.get(&person).copied())?;
            sealed_for.insert(key.clone(), id);
        }
        // `$person` of each person this write drew, in the same change as
        // its first value (RFC 0005, "Where the person id is kept").
        for drawn in &persons.drawn {
            let write = PersonField.set(
                &Default::default(),
                Site::ID,
                author,
                Site::STAMP,
                Some(drawn.person),
            );
            operations.push(field_op::encode(
                &PersonField,
                &write,
                drawn.object,
                &drawn.collection,
                PERSON_FIELD,
            ));
        }
        for key in order {
            let (collection, intent) = &intents[&key];
            let (object, name) = &key;
            let field = self
                .model
                .field(collection, name)
                .expect("a recorded field is in the model");
            let held = match bases.remove(&key) {
                Some(base) => Some(base),
                None => view
                    .get(space, &format!("{prefix}{collection}"), *object)
                    .map_err(storage)?
                    .and_then(|mut row| row.fields.remove(name)),
            };
            let state = held.unwrap_or_else(|| field.empty());
            let site = Site {
                object: *object,
                collection,
                name,
                space,
                author,
                nodes: vocabularies.nodes(collection, name),
            };
            let seal = sealed_for.get(&key).map(|id| (persons.key(*id), *id));
            operations.extend(site.encode(field, &state, intent, seal)?);
        }
        let ids = created.into_iter().map(|(id, _)| ObjectId(id)).collect();
        Ok((operations, ids))
    }
}

/// The target of the person link `link` of `object`, and its
/// collection, as the copy holds it after this transaction's own
/// writes; `NoPerson` when the link is unset or names no object the
/// copy or the transaction holds.
#[allow(clippy::too_many_arguments)]
fn person_link(
    model: &Model,
    view: &View,
    space: CoreSpaceId,
    created: &[(CoreObjectId, String)],
    intents: &BTreeMap<(CoreObjectId, String), (String, Intent)>,
    object: CoreObjectId,
    collection: &str,
    link: &str,
) -> Result<(CoreObjectId, String), Error> {
    let no_person = || {
        Error::new(
            ErrorCode::NoPerson,
            crate::texts::error::person_link_unset(link, collection),
        )
    };
    let target = match intents.get(&(object, link.to_owned())) {
        Some((_, Intent::Set(Value(Repr::Id(target))))) => target.0,
        Some(_) => return Err(no_person()),
        None => {
            let Some(Field::Link(field)) = model.field(collection, link) else {
                return Err(no_person());
            };
            let state = view
                .get(space, collection, object)
                .map_err(storage)?
                .and_then(|mut row| row.fields.remove(link));
            let Some(FieldState::Basic(state)) = state else {
                return Err(no_person());
            };
            match field
                .read(&state)
                .value
                .filter(|e| e.known)
                .map(|e| e.value)
            {
                Some(cbor::Value::Bytes(bytes)) => {
                    CoreObjectId(bytes.try_into().map_err(|_| no_person())?)
                }
                _ => return Err(no_person()),
            }
        }
    };
    let Some(Field::Link(field)) = model.field(collection, link) else {
        return Err(no_person());
    };
    if let Some((_, of)) = created.iter().find(|(id, _)| *id == target) {
        return Ok((target, of.clone()));
    }
    for of in &field.collections {
        if held(view, space, &[], of, target, "").is_ok() {
            return Ok((target, of.clone()));
        }
    }
    Err(no_person())
}

/// The state of the deletion of `object`, which the copy holds in
/// `collection` or this transaction created there; `NotFound` otherwise.
fn held(
    view: &View,
    space: CoreSpaceId,
    created: &[(CoreObjectId, String)],
    collection: &str,
    object: CoreObjectId,
    prefix: &str,
) -> Result<ncdb_core::basic::State, Error> {
    let not_found = || {
        Error::new(
            ErrorCode::NotFound,
            crate::texts::error::no_such_object(ObjectId(object), collection),
        )
    };
    let in_view = format!("{prefix}{collection}");
    let row = view.get(space, &in_view, object).map_err(storage)?;
    match row {
        Some(row)
            if row.object.collection().value.map(|e| e.value)
                == Some(cbor::Value::Text(in_view)) =>
        {
            // The trace of a move takes no write: the object lives on in
            // the space it moved to (RFC 0016, "The SDK call and its
            // notice").
            if let Some(to) = row.object.moved_to() {
                return Err(Error::new(
                    ErrorCode::Moved,
                    crate::texts::error::object_moved(ObjectId(object), crate::id::SpaceId(to)),
                ));
            }
            Ok(row.object.deletion().clone())
        }
        _ if created.contains(&(object, collection.to_owned())) => Ok(Default::default()),
        _ => Err(not_found()),
    }
}
