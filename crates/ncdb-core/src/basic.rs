//! Basic values: strings, numbers, booleans and a choice from a fixed list,
//! merged as RFC 0004 ("Basic values") defines it. The last writer wins on
//! read; the writes that lost stay in the state as conflicts until someone
//! writes having seen them.

use std::collections::{BTreeMap, BTreeSet};

use crate::cbor::{self, Key, Value};
use crate::clock::Hlc;
use crate::field::{FieldType, Outcome};
use crate::ids::{MemberId, OperationId};
use crate::texts;

/// The kind of a basic value field, as the schema declares it.
///
/// A new field type adds a variant, so a match outside `ncdb-core` needs a
/// wildcard arm (NOC-441):
///
/// ```compile_fail
/// fn name(kind: &ncdb_core::basic::Kind) -> &'static str {
///     use ncdb_core::basic::Kind;
///     match kind {
///         Kind::Text => "text",
///         Kind::Integer => "integer",
///         Kind::Float => "float",
///         Kind::Boolean => "boolean",
///         Kind::Choice(_) => "choice",
///         Kind::Date => "date",
///         Kind::Timestamp => "timestamp",
///         Kind::InlineFile => "inline file",
///         Kind::StoredFile => "stored file",
///     }
/// }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Kind {
    /// Any Unicode string, stored as written.
    Text,
    /// A 64-bit signed integer.
    Integer,
    /// An IEEE 754 binary64 float.
    Float,
    /// True or false.
    Boolean,
    /// One of the options the schema lists.
    Choice(BTreeSet<String>),
    /// A calendar day: days since 1970-01-01, from 0001-01-01 to
    /// 9999-12-31 (RFC 0004, "Days and points in time").
    Date,
    /// A point in time: milliseconds since 1970-01-01T00:00:00.000Z, from
    /// 0001-01-01T00:00:00.000Z to 9999-12-31T23:59:59.999Z.
    Timestamp,
    /// An inline file (RFC 0004, "Inline files"): a map of its blocks of
    /// [`INLINE_FILE_BLOCK`] bytes (key 1), its size (2), its media type
    /// (3) and an optional name (4), of at most [`INLINE_FILE_LIMIT`] bytes.
    InlineFile,
    /// A stored file's field (RFC 0022, "How a field refers to a stored
    /// file"): its value is the reference, a
    /// [`FileReference`](crate::file_reference::FileReference).
    StoredFile,
}

/// The largest inline file, in bytes: 256 KiB (RFC 0022, "The inline
/// file").
pub const INLINE_FILE_LIMIT: usize = 262_144;

/// The size of an inline file's blocks, the last one shorter: 64 KiB.
pub const INLINE_FILE_BLOCK: usize = 65_536;

/// The last key of an inline file's map a member must understand; keys
/// above it may be ignored (RFC 0004, "Inline files").
pub(crate) const LAST_MUST_UNDERSTAND_FILE_KEY: u64 = 63;

/// The first and the last day a day field holds, in days since 1970-01-01:
/// 0001-01-01 and 9999-12-31 (RFC 0004, "Days and points in time").
pub const DAYS: std::ops::RangeInclusive<i64> = -719_162..=2_932_896;

/// The first and the last point in time a point-in-time field holds, in
/// milliseconds since 1970-01-01T00:00:00.000Z: 0001-01-01T00:00:00.000Z
/// and 9999-12-31T23:59:59.999Z.
pub const MILLISECONDS: std::ops::RangeInclusive<i64> = -62_135_596_800_000..=253_402_300_799_999;

/// What a field lets a member write: the values of a [`Kind`], object ids,
/// which links hold (RFC 0004, "Links"), or references, a space id and an
/// object id (RFC 0004, "References"). Internal to the core, so the public
/// `Kind` keeps its variants.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Values<'a> {
    /// The values of a kind.
    Of(&'a Kind),
    /// Object ids, as 16 bytes.
    ObjectIds,
    /// References, `[space id, object id]`, each 16 bytes.
    References,
    /// The value of the hidden field `$person`, `{1: person id, 2:
    /// person-key id}` (RFC 0005, "Where the person id is kept").
    Persons,
}

/// The basic value field type: a field of one [`Kind`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BasicValue {
    /// What the schema lets a member write.
    pub kind: Kind,
}

/// The one operation of a basic value, RFC 0004's set(value, replaces).
///
/// Its `Debug` output hides the value, as [`Value`]'s does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write {
    /// The operation's id.
    pub id: OperationId,
    /// The member that signed the change.
    pub author: MemberId,
    /// The change's clock.
    pub stamp: Hlc,
    /// The value written; `Value::Null` clears the field.
    pub value: Value,
    /// The writes the author's copy held as the field's state when it made
    /// the write: the winner and every conflict.
    pub replaces: BTreeSet<OperationId>,
}

/// The state of one basic value field: every write it received.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    writes: BTreeMap<OperationId, Write>,
}

/// One live write, as the app reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The write's operation id.
    pub id: OperationId,
    /// Who wrote it.
    pub author: MemberId,
    /// When, by its change's clock.
    pub stamp: Hlc,
    /// The value as written, also when the reader's schema does not allow
    /// it (an option a newer schema added).
    pub value: Value,
    /// Whether the reader's schema allows the value.
    pub known: bool,
}

/// What the app reads of a basic value field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    /// The winning write, or `None` when no write is live.
    pub value: Option<Entry>,
    /// The losing live writes whose value differs from the winner's, in
    /// stamp order.
    pub conflicts: Vec<Entry>,
}

/// A value the field's kind does not allow. Says nothing about the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutsideSchema;

impl core::fmt::Display for OutsideSchema {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(texts::VALUE_OUTSIDE_SCHEMA)
    }
}

impl std::error::Error for OutsideSchema {}

impl BasicValue {
    /// A new write of `value`, which replaces what `state` holds: the
    /// winner and every conflict. Refuses a value the kind does not allow.
    pub fn set(
        &self,
        state: &State,
        id: OperationId,
        author: MemberId,
        stamp: Hlc,
        value: Value,
    ) -> Result<Write, OutsideSchema> {
        Values::Of(&self.kind).set(state, id, author, stamp, value)
    }
}

impl Values<'_> {
    /// A new write of `value`, which replaces what `state` holds. Refuses a
    /// value these values do not include, except the empty value.
    pub(crate) fn set(
        self,
        state: &State,
        id: OperationId,
        author: MemberId,
        stamp: Hlc,
        value: Value,
    ) -> Result<Write, OutsideSchema> {
        if !self.allows_or_null(&value) {
            return Err(OutsideSchema);
        }
        Ok(Write {
            id,
            author,
            stamp,
            value,
            replaces: state.live().iter().map(|w| w.id).collect(),
        })
    }

    /// Whether `value` is one of these values. The empty value is not.
    pub(crate) fn allows(self, value: &Value) -> bool {
        match self {
            Values::Of(kind) => kind.allows(value),
            Values::ObjectIds => matches!(value, Value::Bytes(id) if id.len() == 16),
            Values::References => crate::reference::target(value).is_some(),
            Values::Persons => crate::personal::Person::from_value(value).is_some(),
        }
    }

    /// Whether a basic value allows `value`. `Value::Null`, the empty
    /// value, clears a field of any kind.
    fn allows_or_null(self, value: &Value) -> bool {
        matches!(value, Value::Null) || self.allows(value)
    }

    fn entry(self, write: &Write) -> Entry {
        Entry {
            id: write.id,
            author: write.author,
            stamp: write.stamp,
            value: write.value.clone(),
            known: self.allows_or_null(&write.value),
        }
    }

    /// The read value of a basic value field of these values.
    pub(crate) fn read(self, state: &State) -> Read {
        let mut live = state.live();
        let Some(winner) = live.pop() else {
            return Read {
                value: None,
                conflicts: Vec::new(),
            };
        };
        Read {
            value: Some(self.entry(winner)),
            conflicts: live
                .into_iter()
                .filter(|w| w.value != winner.value)
                .map(|w| self.entry(w))
                .collect(),
        }
    }
}

impl Kind {
    /// Whether `value` is a value of this kind. The empty value is not.
    pub fn allows(&self, value: &Value) -> bool {
        const MAX: u64 = i64::MAX as u64;
        match (self, value) {
            (Kind::Text, Value::Text(_))
            | (Kind::Float, Value::Float(_))
            | (Kind::Boolean, Value::Bool(_)) => true,
            (Kind::Integer, Value::Unsigned(n) | Value::Negative(n)) => *n <= MAX,
            (Kind::Choice(options), Value::Text(option)) => options.contains(option),
            (Kind::Date, value) => integer(value).is_some_and(|n| DAYS.contains(&n)),
            (Kind::Timestamp, value) => integer(value).is_some_and(|n| MILLISECONDS.contains(&n)),
            (Kind::InlineFile, value) => inline_file(value),
            (Kind::StoredFile, value) => {
                crate::file_reference::FileReference::from_value(value).is_ok()
            }
            _ => false,
        }
    }
}

/// Whether `value` is a map with a key 5 to 63, which an inline file's
/// reader must understand and this one does not know.
pub(crate) fn unknown_file_key(value: &Value) -> bool {
    let unknown = 5..=LAST_MUST_UNDERSTAND_FILE_KEY;
    matches!(value, Value::Map(map) if map.keys().any(|key| matches!(key, Key::Unsigned(k) if unknown.contains(k))))
}

/// Whether `value` is an inline file in RFC 0004's form: blocks of
/// [`INLINE_FILE_BLOCK`] bytes, the last one shorter and not empty unless
/// it is the only one; a size that is their sum and at most
/// [`INLINE_FILE_LIMIT`]; a media type; a name, if any, as text; and no key
/// 5 to 63, which this member does not understand. Keys from 64 up are
/// ignored.
fn inline_file(value: &Value) -> bool {
    let Value::Map(map) = value else {
        return false;
    };
    let (mut blocks, mut size, mut media_type) = (None, None, false);
    for (key, value) in map {
        match (key, value) {
            (Key::Unsigned(1), Value::Array(items)) => blocks = Some(items),
            (Key::Unsigned(2), Value::Unsigned(n)) => size = Some(*n),
            (Key::Unsigned(3), Value::Text(_)) => media_type = true,
            (Key::Unsigned(4), Value::Text(_)) => {}
            (Key::Unsigned(key), _) if *key > LAST_MUST_UNDERSTAND_FILE_KEY => {}
            _ => return false,
        }
    }
    let (Some(blocks), Some(size), true) = (blocks, size, media_type) else {
        return false;
    };
    let Some((last, full)) = blocks.split_last() else {
        return false;
    };
    let lengths = full.iter().map(|block| match block {
        Value::Bytes(bytes) if bytes.len() == INLINE_FILE_BLOCK => Some(bytes.len()),
        _ => None,
    });
    let last = match last {
        Value::Bytes(bytes) if bytes.len() <= INLINE_FILE_BLOCK => bytes.len(),
        _ => return false,
    };
    if last == 0 && !full.is_empty() {
        return false;
    }
    let Some(total) = lengths.sum::<Option<usize>>().map(|n| n + last) else {
        return false;
    };
    total <= INLINE_FILE_LIMIT && u64::try_from(total) == Ok(size)
}

/// A CBOR integer as an `i64`, when it is one that fits.
fn integer(value: &Value) -> Option<i64> {
    match value {
        Value::Unsigned(n) => i64::try_from(*n).ok(),
        Value::Negative(n) => i64::try_from(*n).ok().map(|n| -1 - n),
        _ => None,
    }
}

impl Write {
    /// Stamp order (RFC 0004, "Tie-break"): the stamp, then the author
    /// member id, then the operation id. A total order, the same on every
    /// member.
    fn order(&self) -> (Hlc, MemberId, OperationId) {
        (self.stamp, self.author, self.id)
    }
}

impl State {
    /// R: the ids every received write replaces.
    fn replaced(&self) -> BTreeSet<OperationId> {
        self.writes
            .values()
            .flat_map(|w| w.replaces.iter().copied())
            .collect()
    }

    /// L: the writes no received write replaces, in stamp order.
    fn live(&self) -> Vec<&Write> {
        let replaced = self.replaced();
        let mut live: Vec<&Write> = self
            .writes
            .values()
            .filter(|w| !replaced.contains(&w.id))
            .collect();
        live.sort_by_key(|w| w.order());
        live
    }
}

impl FieldType for BasicValue {
    type State = State;
    type Operation = Write;
    type Read = Read;

    fn apply(&self, state: &mut State, op: &Write) {
        state.insert(op);
    }

    fn state_bytes(&self, state: &State) -> Vec<u8> {
        state.bytes()
    }

    fn read(&self, state: &State) -> Read {
        Values::Of(&self.kind).read(state)
    }

    fn outcome(&self, state: &State, id: OperationId) -> Option<Outcome> {
        state.outcome(id)
    }
}

/// What every basic value field does alike, whatever its values: a link
/// merges by these too.
impl State {
    /// Keeps every write it receives; the live writes and the replaced ids
    /// are computed from them, so the state is a function of the set of
    /// writes, whatever their order or repeats.
    pub(crate) fn insert(&mut self, op: &Write) {
        self.writes.entry(op.id).or_insert_with(|| op.clone());
    }

    /// Every write received, live or replaced, in operation id order.
    pub fn writes(&self) -> impl Iterator<Item = &Write> {
        self.writes.values()
    }

    /// The canonical CBOR (RFC 0002's profile) of every write received, in
    /// operation id order: `[[id, author, stamp, value, [replaced id…]]…]`,
    /// with an id as `[change id, position]`. The bytes of the local view,
    /// not a wire format.
    pub(crate) fn bytes(&self) -> Vec<u8> {
        let id = |id: &OperationId| {
            Value::Array(vec![
                Value::Bytes(id.change.0.to_vec()),
                Value::Unsigned(id.position),
            ])
        };
        let writes = self
            .writes
            .values()
            .map(|w| {
                Value::Array(vec![
                    id(&w.id),
                    Value::Bytes(w.author.0.to_vec()),
                    Value::Unsigned(w.stamp.0),
                    w.value.clone(),
                    Value::Array(w.replaces.iter().map(id).collect()),
                ])
            })
            .collect();
        cbor::encode(&Value::Array(writes))
    }

    /// Replaced by the received write with the lowest operation id that
    /// names it; otherwise visible when it is the winner or holds the
    /// winner's value, and lost when it is a listed conflict.
    pub(crate) fn outcome(&self, id: OperationId) -> Option<Outcome> {
        self.writes.get(&id)?;
        if let Some(by) = self.writes.values().find(|w| w.replaces.contains(&id)) {
            return Some(Outcome::Replaced(by.id));
        }
        let winner = self.live().pop().map(|w| &w.value);
        Some(if winner == Some(&self.writes[&id].value) {
            Outcome::Visible
        } else {
            Outcome::Lost
        })
    }
}
