//! The part of a member's model the local view needs (RFC 0006): each
//! collection with its fields and their field types, and the declared
//! indexes, each with its collection, its ordered fields with a direction
//! each, and how many leading fields a query fixes with equality.
//!
//! The view reads it only from the member's `model.lock.json` (RFC 0005),
//! through [`Model::from_lock`]. It is a working name of the core, not the
//! SDK's API.

use std::collections::BTreeMap;
use std::sync::Arc;

use ncdb_plugin::{Data, ErasedField, Outcome, WriteError, Written};

use sha2::{Digest, Sha256};

use crate::basic::{self, BasicValue, Kind};
use crate::cbor::{self, Key, Value};
use crate::ids::OperationId;
use crate::link::{Link, Links};
pub use crate::model_lock::Scope;
use crate::model_lock::{Person, Refusal};
use crate::personal::PersonField;
use crate::reference::Reference;
use crate::set::{self, Set};
use crate::texts;

/// The model the view folds by: collections by name, each a map of field
/// names to field types, and the declared indexes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Model {
    /// The `model.id` of the lock, which the core writes into every sealed
    /// payload and compares with key 64 of every payload it receives.
    pub id: [u8; 16],
    /// The `model.version` of the lock.
    pub version: u64,
    /// The collections, by name, with their fields by name.
    pub collections: BTreeMap<String, BTreeMap<String, Field>>,
    /// The declared indexes.
    pub indexes: Vec<Index>,
    /// The fields of each collection that the lock names with a type no
    /// code implements, a plugin type or rich text, each with that type id
    /// and rule: their operations park as "unknown type" (RFC 0011, "A type
    /// that is not registered").
    pub unregistered: BTreeMap<String, BTreeMap<String, (String, u64)>>,
    /// The personal fields, by collection and field, each with whom it is
    /// about (RFC 0005, "Personal fields"). The fold keeps a personal
    /// field's plaintext only while its person key is held and the person
    /// is not erased (RFC 0006, "What the view stores in plaintext").
    pub personal: BTreeMap<String, BTreeMap<String, Person>>,
    /// The model the SDK ships beside the app's lock, the account space's
    /// (RFC 0010, "The account space"), when the database folds one: its
    /// collections sit among the app's, each under its name with
    /// [`RESERVED`] in front, and a space whose genesis names its id folds
    /// by them alone.
    pub reserved: Option<Reserved>,
    /// The edge collections, each with its two end names in the order of
    /// `edge` in the lock (RFC 0018, "`nc.edge`"): the SDK derives an edge's id from
    /// its ends and refuses an update of an end.
    pub edges: BTreeMap<String, [String; 2]>,
}

/// What the view keeps of a shipped model besides its collections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reserved {
    /// Its `model.id`, which the genesis of each of its spaces names.
    pub id: [u8; 16],
    /// Its `model.version`.
    pub version: u64,
}

/// What the view puts in front of a shipped model's collection names: a
/// name that starts with `$` is reserved for the core, so no app declares
/// one (RFC 0005, "Names"; RFC 0010, "The account space").
pub const RESERVED: &str = "$";

/// The name the view holds a shipped model's collection under.
pub fn reserved_name(collection: &str) -> String {
    format!("{RESERVED}{collection}")
}

/// A field and its field type (RFC 0004).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    /// A basic value.
    Basic(BasicValue),
    /// A link to one object.
    Link(Link),
    /// A set of basic values.
    Set(Set),
    /// Links to many objects.
    Links(Links),
    /// A reference to one object, in any space (RFC 0004, "References").
    Ref(Reference),
    /// The hidden field `$person` of an object that can be a person (RFC
    /// 0005, "Where the person id is kept").
    Person(PersonField),
    /// A field of a plugin type, with the code registered for it (RFC
    /// 0011).
    Plugin(PluginField),
    /// Rich text, `ncdb/richText` rule 1 (RFC 0013), with the compiler cfg
    /// `ncdb_rich_text`.
    #[cfg(ncdb_rich_text)]
    RichText(crate::rich_text::RichText),
}

/// A field of a plugin type: its type id, rule and `config`, and the code
/// the registry gave it, configured for this field (RFC 0011, "The field
/// type a plugin implements"). Two are equal when their type id, rule and
/// `config` are: the code is the one the registry holds for them.
#[derive(Clone)]
pub struct PluginField {
    /// The type id, `<namespace>/<name>`.
    pub type_id: String,
    /// The rule version.
    pub rule: u64,
    /// The canonical bytes of the field's `config`, empty without one.
    pub config: Vec<u8>,
    pub(crate) code: Arc<dyn ErasedField>,
}

impl PluginField {
    /// What the app reads from the field's stored state, or `None` for
    /// bytes the plugin did not write.
    pub fn read(&self, state: &[u8]) -> Option<Data> {
        self.code.read(Some(state))
    }

    /// Where the operation `id` went in the field's stored state, or
    /// `None` when the state never received it.
    pub fn outcome(&self, state: &[u8], id: OperationId) -> Option<Outcome> {
        self.code.outcome(Some(state), id)
    }

    /// The operations, each a number and its arguments, that carry out
    /// `intent` against the field's stored state, as the plugin's `write`
    /// makes them; or why not (RFC 0011, "The field type a plugin
    /// implements").
    pub fn write(&self, state: &[u8], intent: &Data) -> Result<Vec<Written>, WriteError> {
        self.code.write(Some(state), intent)
    }
}

impl PartialEq for PluginField {
    fn eq(&self, other: &PluginField) -> bool {
        (&self.type_id, self.rule, &self.config) == (&other.type_id, other.rule, &other.config)
    }
}

impl Eq for PluginField {}

impl std::fmt::Debug for PluginField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginField")
            .field("type_id", &self.type_id)
            .field("rule", &self.rule)
            .finish_non_exhaustive()
    }
}

/// The merge state of one field, as its field type keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldState {
    /// The state of a basic value, a link or a reference.
    Basic(basic::State),
    /// The state of a set or of links.
    Set(set::State),
    /// The state of a plugin field, as the plugin's code encodes it.
    Plugin(Vec<u8>),
    /// The state of a rich-text field, with the compiler cfg `ncdb_rich_text`.
    #[cfg(ncdb_rich_text)]
    RichText(crate::rich_text::State),
}

/// A declared index (RFC 0006, "Declared indexes").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    /// The index's name, unique in its collection: two collections may
    /// each have an index of the same name, as the lock scopes them.
    pub name: String,
    /// The collection it orders.
    pub collection: String,
    /// The fields it orders by, each with its direction. Each is a field
    /// with a single sortable value: a basic value, a link or a reference.
    pub keys: Vec<(String, Direction)>,
    /// How many leading keys a query fixes with equality, after the space
    /// id when the index runs in one space.
    pub equality: usize,
    /// Whether the index spans every space of the member, or runs in one
    /// and puts the space id first (RFC 0006, "Declared indexes").
    pub scope: Scope,
}

/// The direction of one key of an index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Smallest first; an unset value first.
    Ascending,
    /// Largest first; an unset value last.
    Descending,
}

/// Why a model cannot be folded into a view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Invalid {
    /// The lock breaks the rules RFC 0005 gives a lock on its own.
    Lock(Vec<Refusal>),
    /// Two indexes of one collection share a name.
    DuplicateIndex {
        /// The collection.
        collection: String,
        /// The index's name.
        index: String,
    },
    /// The index names a collection the model does not have.
    UnknownCollection(String),
    /// The index orders by a field the collection does not have, or by one
    /// without a single sortable value.
    UnsortableKey(String),
    /// The index fixes more keys with equality than it has.
    Equality(String),
    /// The shipped model has the `model.id` of the app's lock, so a space
    /// could not say which of the two it folds by.
    ReservedId,
}

/// What a developer reads: a lock's refusals print their lines, as
/// `ncdb model build` does; each finding of [`Model::validate`] its own
/// text (texts/core/, NOC-343).
impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Invalid::Lock(refusals) => {
                let lines: Vec<String> = refusals.iter().flat_map(Refusal::lines).collect();
                lines.join("\n")
            }
            Invalid::DuplicateIndex { collection, index } => {
                texts::view_invalid_duplicate_index(collection, index)
            }
            Invalid::UnknownCollection(index) => texts::view_invalid_unknown_collection(index),
            Invalid::UnsortableKey(index) => texts::view_invalid_unsortable_key(index),
            Invalid::Equality(index) => texts::view_invalid_equality(index),
            Invalid::ReservedId => texts::VIEW_INVALID_RESERVED_ID.to_owned(),
        };
        f.write_str(&text)
    }
}

impl Field {
    /// Whether the field has a column in `c_<collection>`: a single value
    /// that sorts (RFC 0006, "Where the view lives").
    pub fn has_column(&self) -> bool {
        matches!(self, Field::Basic(_) | Field::Link(_) | Field::Ref(_))
    }

    /// The state of the field nobody has written.
    pub fn empty(&self) -> FieldState {
        match self {
            Field::Basic(_) | Field::Link(_) | Field::Ref(_) | Field::Person(_) => {
                FieldState::Basic(basic::State::default())
            }
            Field::Set(_) | Field::Links(_) => FieldState::Set(set::State::default()),
            Field::Plugin(plugin) => FieldState::Plugin(plugin.code.initial()),
            #[cfg(ncdb_rich_text)]
            Field::RichText(_) => FieldState::RichText(Default::default()),
        }
    }
}

/// The entries of `map`, by collection and field, that `other` holds alike
/// and that `kept` keeps (`Model::shared_with`).
fn within<T: Clone + PartialEq>(
    map: &BTreeMap<String, BTreeMap<String, T>>,
    other: &BTreeMap<String, BTreeMap<String, T>>,
    kept: impl Fn(&str, &str) -> bool,
) -> BTreeMap<String, BTreeMap<String, T>> {
    map.iter()
        .map(|(collection, fields)| {
            let fields: BTreeMap<_, _> = fields
                .iter()
                .filter(|(name, value)| {
                    kept(collection, name)
                        && other.get(collection).and_then(|o| o.get(*name)) == Some(*value)
                })
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            (collection.clone(), fields)
        })
        .filter(|(_, fields)| !fields.is_empty())
        .collect()
}

impl Model {
    /// The part of this model that `serving` declares alike: each
    /// collection, field and index both hold the same way. While a rebuild
    /// runs, the tables that serve were folded by `serving`, the model of
    /// the stored lock, and an app that opened the view with this model
    /// reads and queries only what both know (NOC-719): an old client
    /// "cannot read, query or index data in fields it does not know"
    /// (RFC 0005, "Data from a newer model"). The id, the version and the
    /// shipped model stay `serving`'s, whose tables answer.
    pub fn shared_with(&self, serving: &Model) -> Model {
        let alike = |collection: &String, name: &String, field: &Field| {
            serving
                .collections
                .get(collection)
                .and_then(|fields| fields.get(name))
                == Some(field)
        };
        let collections: BTreeMap<String, BTreeMap<String, Field>> = self
            .collections
            .iter()
            .filter(|(collection, _)| serving.collections.contains_key(*collection))
            .map(|(collection, fields)| {
                let fields = fields
                    .iter()
                    .filter(|(name, field)| alike(collection, name, field))
                    .map(|(name, field)| (name.clone(), field.clone()))
                    .collect();
                (collection.clone(), fields)
            })
            .collect();
        Model {
            id: serving.id,
            version: serving.version,
            // An unregistered field is no field of its collection.
            unregistered: within(
                &self.unregistered,
                &serving.unregistered,
                |collection, _| collections.contains_key(collection),
            ),
            personal: within(&self.personal, &serving.personal, |collection, name| {
                collections
                    .get(collection)
                    .is_some_and(|fields| fields.contains_key(name))
            }),
            indexes: self
                .indexes
                .iter()
                .filter(|index| serving.indexes.contains(index))
                .cloned()
                .collect(),
            reserved: serving.reserved,
            edges: self
                .edges
                .iter()
                .filter(|(collection, ends)| serving.edges.get(*collection) == Some(*ends))
                .map(|(collection, ends)| (collection.clone(), ends.clone()))
                .collect(),
            collections,
        }
    }

    /// Whom the field `name` of `collection` is about, if it is personal.
    pub fn person(&self, collection: &str, name: &str) -> Option<&Person> {
        self.personal.get(collection)?.get(name)
    }

    /// The field type of a field.
    pub fn field(&self, collection: &str, field: &str) -> Option<&Field> {
        self.collections.get(collection)?.get(field)
    }

    /// Whether the lock names `field` of `collection` with a type no code
    /// implements, a plugin type or rich text.
    pub fn unregistered(&self, collection: &str, field: &str) -> bool {
        self.unregistered_type(collection, field).is_some()
    }

    /// The type id and rule the lock names for `field` of `collection`,
    /// when no code implements them.
    pub fn unregistered_type(&self, collection: &str, field: &str) -> Option<(&str, u64)> {
        let (type_id, rule) = self.unregistered.get(collection)?.get(field)?;
        Some((type_id.as_str(), *rule))
    }

    /// The declared index of `collection` with this name.
    pub fn index(&self, collection: &str, name: &str) -> Option<&Index> {
        self.indexes
            .iter()
            .find(|index| index.collection == collection && index.name == name)
    }

    /// Checks that every index has a name no other index of its collection
    /// has, names a collection, orders by fields with a column (a field of
    /// the collection or, through a reference, of its target), and fixes
    /// at most its keys with equality.
    pub fn validate(&self) -> Result<(), Invalid> {
        for (n, index) in self.indexes.iter().enumerate() {
            let name = || index.name.clone();
            let twin = |i: &Index| i.collection == index.collection && i.name == index.name;
            if self.indexes[..n].iter().any(twin) {
                return Err(Invalid::DuplicateIndex {
                    collection: index.collection.clone(),
                    index: name(),
                });
            }
            if !self.collections.contains_key(&index.collection) {
                return Err(Invalid::UnknownCollection(name()));
            }
            let sortable = |(key, _): &(String, Direction)| {
                self.key_field(&index.collection, key)
                    .is_some_and(Field::has_column)
            };
            if !index.keys.iter().all(sortable) {
                return Err(Invalid::UnsortableKey(name()));
            }
            if index.equality > index.keys.len() {
                return Err(Invalid::Equality(name()));
            }
        }
        Ok(())
    }

    /// The SHA-256 of the model's canonical CBOR: equal models, equal
    /// hashes. The view stores it in `meta`, and a page cursor carries it.
    pub fn hash(&self) -> [u8; 32] {
        let text = |s: &str| Value::Text(s.to_owned());
        let collections = self
            .collections
            .iter()
            .map(|(name, fields)| {
                let fields = fields
                    .iter()
                    .map(|(name, field)| (Key::Text(name.clone()), field.describe()))
                    .collect();
                (Key::Text(name.clone()), Value::Map(fields))
            })
            .collect();
        let indexes = self
            .indexes
            .iter()
            .map(|index| {
                let keys = index
                    .keys
                    .iter()
                    .map(|(key, direction)| {
                        let descending = *direction == Direction::Descending;
                        Value::Array(vec![text(key), Value::Bool(descending)])
                    })
                    .collect();
                Value::Array(vec![
                    text(&index.name),
                    text(&index.collection),
                    Value::Array(keys),
                    Value::Unsigned(index.equality as u64),
                    Value::Bool(index.scope == Scope::Space),
                ])
            })
            .collect();
        let mut model = vec![Value::Map(collections), Value::Array(indexes)];
        // A model without a shipped one hashes as it did before there were
        // shipped models, so the views it folded stay current.
        if let Some(reserved) = &self.reserved {
            model.push(Value::Array(vec![
                Value::Bytes(reserved.id.to_vec()),
                Value::Unsigned(reserved.version),
            ]));
        }
        let model = Value::Array(model);
        Sha256::digest(cbor::encode(&model)).into()
    }
}

impl Field {
    /// The field type as a CBOR value, for the model's hash.
    fn describe(&self) -> Value {
        let collections = |c: &std::collections::BTreeSet<String>| {
            Value::Array(c.iter().map(|c| Value::Text(c.clone())).collect())
        };
        match self {
            Field::Basic(t) => Value::Array(vec![Value::Unsigned(0), describe(&t.kind)]),
            Field::Link(t) => Value::Array(vec![Value::Unsigned(1), collections(&t.collections)]),
            Field::Set(t) => Value::Array(vec![Value::Unsigned(2), describe(&t.kind)]),
            Field::Links(t) => Value::Array(vec![Value::Unsigned(3), collections(&t.collections)]),
            Field::Ref(t) => Value::Array(vec![Value::Unsigned(4), collections(&t.collections)]),
            Field::Person(_) => Value::Array(vec![Value::Unsigned(5)]),
            Field::Plugin(t) => Value::Array(vec![
                Value::Unsigned(6),
                Value::Text(t.type_id.clone()),
                Value::Unsigned(t.rule),
                Value::Bytes(t.config.clone()),
            ]),
            #[cfg(ncdb_rich_text)]
            Field::RichText(_) => Value::Array(vec![Value::Unsigned(7)]),
        }
    }
}

/// A kind of basic value as a CBOR value, for the model's hash.
fn describe(kind: &Kind) -> Value {
    match kind {
        Kind::Text => Value::Unsigned(0),
        Kind::Integer => Value::Unsigned(1),
        Kind::Float => Value::Unsigned(2),
        Kind::Boolean => Value::Unsigned(3),
        Kind::Date => Value::Unsigned(4),
        Kind::Timestamp => Value::Unsigned(5),
        Kind::Choice(options) => {
            Value::Array(options.iter().map(|o| Value::Text(o.clone())).collect())
        }
    }
}
