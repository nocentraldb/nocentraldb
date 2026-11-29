//! References reached through a trace (RFC 0018, "An end that moves"). A
//! member that holds only the new space of a move reads a reference to the
//! moved object as not accessible, so the SDK lists, per space, the
//! references in this member's copies whose target it reads through the
//! trace of a move, and writes them with the space the traces lead to.
//!
//! - [`References::through_traces`] lists them, computed from the member's
//!   copies when the app asks, as RFC 0016 computes later edits.
//! - [`References::follow`] writes the listed references as one write of
//!   the space. An end of an edge cannot change, so following one replaces
//!   the edge: the write deletes it and creates the edge of the new ends,
//!   with its fields copied, and [`Written::ids`] gives the new edge's id
//!   (Carsten, 2026-11-29, NOC-622 Q2 A).
//!
//! The names are the owner's (Carsten, 2026-11-29, NOC-622 Q3).

use std::collections::BTreeSet;

use ncdb_core::change::WriterModel;
use ncdb_core::ids::{ObjectId as CoreObjectId, SpaceId as CoreSpaceId};
use ncdb_core::reference::MAX_TRACES;
use ncdb_core::view::Field;

use crate::db::{Inner, lock};
use crate::error::{Error, ErrorCode, storage};
use crate::id::ObjectId;
use crate::object::Object;
use crate::space::{Space, Written, not_stopped, writable, write_change};
use crate::tx::Transaction;
use crate::value::{Reference, Repr, Value};

/// The references of one space that its member reads through a trace
/// (RFC 0018, "An end that moves"): `space.references()`.
pub struct References<'a> {
    pub(crate) space: &'a Space,
}

/// A reference whose target this member reads through the trace of a
/// move: the field `field` of the object `id` of `collection`, and `now`,
/// the target in the space its traces lead to.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct StaleReference {
    /// The collection of the object that holds the reference.
    pub collection: String,
    /// The object that holds the reference.
    pub id: ObjectId,
    /// The reference field.
    pub field: String,
    /// The target where its traces lead: the same object id, in the
    /// space it moved to.
    pub now: Reference,
}

impl Space {
    /// The references of this space that this member reads through the
    /// trace of a move (RFC 0018, "An end that moves").
    pub fn references(&self) -> References<'_> {
        References { space: self }
    }
}

impl References<'_> {
    /// Each reference of a live object of this space whose winning value
    /// names a target this member's copies hold as the trace of a move, in
    /// the object's own space or another, with the space the traces lead
    /// to, up to 8 in a row. Listed by collection, object and field. A
    /// reference into a space this member holds no copy of is not listed:
    /// it reads no trace there.
    pub async fn through_traces(&self) -> Result<Vec<StaleReference>, Error> {
        let inner = lock(self.space.inner());
        listed(&inner, self.space.id().0)
    }

    /// Writes each reference of `stale` with the space it names now, as
    /// one write of this space. An end of an edge is followed by replacing
    /// the edge: the write deletes it and creates the edge of its new
    /// ends, both ends followed when both are listed, with the edge's other
    /// fields as this copy reads them and its rich-text documents
    /// re-created; [`Written::ids`] gives each new edge's id, in the order
    /// of `stale`, and the old one is the `id` of its entry. When this copy
    /// holds the edge of the new ends already, the create finds it, as any
    /// create of an edge does, and that edge keeps its own documents.
    ///
    /// A reference that [`through_traces`](Self::through_traces) does not
    /// list as it is now is refused with `InvalidValue`; an edge with a set
    /// plugin field with `NotAllowed`, since a plugin's read is no value
    /// its write takes. A refused call writes nothing. Writing is refused
    /// as [`Space::write`] refuses it.
    pub async fn follow(&self, stale: &[StaleReference]) -> Result<Written, Error> {
        let space = self.space.id();
        let mut inner = lock(self.space.inner());
        let listed = listed(&inner, space.0)?;
        if let Some(s) = stale.iter().find(|s| !listed.contains(s)) {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::reference_not_stale(&s.field, s.id, &s.collection),
            ));
        }
        let model = inner.model.clone();
        let mut tx = Transaction::new(&model).in_space(space.0);
        let mut done: BTreeSet<(&str, ObjectId)> = BTreeSet::new();
        #[cfg(ncdb_rich_text)]
        let mut leased = Vec::new();
        for s in stale {
            if !done.insert((&s.collection, s.id)) {
                continue;
            }
            let mine = stale
                .iter()
                .filter(|o| o.collection == s.collection && o.id == s.id);
            if model.edges.contains_key(&s.collection) {
                let object = Object::read(&inner, space.0, &s.collection, s.id.0)?
                    .expect("a listed object is held");
                #[cfg_attr(not(ncdb_rich_text), allow(unused_mut))]
                let mut values = replaced(&inner, &object, mine)?;
                #[cfg(ncdb_rich_text)]
                {
                    let documents = documents(&inner, &object)?;
                    let id = crate::edge::derive(&model, &s.collection, &values, Some(space.0))?
                        .expect("an edge's id derives from its ends");
                    // The edge of the new ends, when this copy holds it
                    // already, keeps its own documents.
                    let held = Object::read(&inner, space.0, &s.collection, id)?.is_some();
                    for (name, document) in documents.into_iter().filter(|_| !held) {
                        let re_created = crate::rich_text_copy::re_create(
                            &mut inner,
                            space.0,
                            &s.collection,
                            id,
                            &name,
                            &document,
                        );
                        let re_created = match re_created {
                            Ok(re_created) => re_created,
                            Err(error) => {
                                crate::rich_text_copy::release(&mut inner, &leased, false)?;
                                return Err(error);
                            }
                        };
                        values.push((name, re_created.value.clone()));
                        leased.push(re_created);
                    }
                }
                tx.delete(&s.collection, s.id)?;
                tx.create(
                    &s.collection,
                    values.iter().map(|(n, v)| (n.as_str(), v.clone())),
                )?;
            } else {
                let values: Vec<(&str, Value)> = mine
                    .map(|o| (o.field.as_str(), Value::from(o.now)))
                    .collect();
                tx.update(&s.collection, s.id, values)?;
            }
        }
        tx.edges_again(|collection, id| Object::read(&inner, space.0, collection, id))?;
        let writer = WriterModel {
            id: inner.model.id,
            version: inner.model.version,
        };
        let written = write_change(&mut inner, space.0, tx, writer, |inner| {
            writable(inner, space)?;
            not_stopped(inner, space)
        });
        #[cfg(ncdb_rich_text)]
        crate::rich_text_copy::release(&mut inner, &leased, written.is_ok())?;
        written
    }
}

/// The values of the edge that replaces `object`: each end of `stale`
/// with the target it names now, and every other set field as this copy
/// reads it, a set or links of many as the add of its elements.
fn replaced<'s>(
    inner: &Inner,
    object: &Object,
    stale: impl Iterator<Item = &'s StaleReference>,
) -> Result<Vec<(String, Value)>, Error> {
    let fields = &inner.model.collections[object.collection()];
    let mut values: Vec<(String, Value)> = Vec::new();
    for (name, value) in object.fields() {
        let Some(value) = value else { continue };
        let written = match fields.get(name) {
            Some(Field::Basic(_) | Field::Ref(_) | Field::Link(_)) => value.clone(),
            Some(Field::Set(_) | Field::Links(_)) => match &value.0 {
                Repr::List(elements) if !elements.is_empty() => Value::add(elements.to_vec()),
                _ => continue,
            },
            Some(Field::Plugin(_)) => {
                return Err(Error::new(
                    ErrorCode::NotAllowed,
                    crate::texts::error::follow_plugin_later(object.id(), name),
                ));
            }
            _ => continue,
        };
        values.push((name.clone(), written));
    }
    for s in stale {
        values.retain(|(name, _)| *name != s.field);
        values.push((s.field.clone(), Value::from(s.now)));
    }
    Ok(values)
}

/// Each written rich-text field of `object` and its document, which the
/// edge that replaces it gets re-created (RFC 0016, "Its rich-text
/// fields").
#[cfg(ncdb_rich_text)]
fn documents(inner: &Inner, object: &Object) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let fields = &inner.model.collections[object.collection()];
    let mut documents = Vec::new();
    for (name, field) in fields {
        let Field::RichText(_) = field else { continue };
        let document = object.rich_text_document(inner, name)?;
        if !document.is_empty() {
            documents.push((name.clone(), document));
        }
    }
    Ok(documents)
}

/// The references of the live objects of `space` that its member reads
/// through a trace, by collection, object and field.
fn listed(inner: &Inner, space: CoreSpaceId) -> Result<Vec<StaleReference>, Error> {
    let mut stale = Vec::new();
    for (collection, fields) in &inner.model.collections {
        for (name, field) in fields {
            let Field::Ref(reference) = field else {
                continue;
            };
            let ids = inner
                .view
                .ids_with_field(space, collection, name)
                .map_err(storage)?;
            for id in ids {
                let Some(object) = Object::read(inner, space, collection, id)? else {
                    continue;
                };
                if object.deleted() || object.moved_to().is_some() {
                    continue;
                }
                let Some(Some(Value(Repr::Ref(target)))) = object.fields().get(name) else {
                    continue;
                };
                if let Some(at) = led_to(inner, &reference.collections, target)? {
                    stale.push(StaleReference {
                        collection: collection.clone(),
                        id: ObjectId(id),
                        field: name.clone(),
                        now: Reference::new(crate::id::SpaceId(at), target.id),
                    });
                }
            }
        }
    }
    stale.sort_by(|a, b| (&a.collection, a.id, &a.field).cmp(&(&b.collection, b.id, &b.field)));
    Ok(stale)
}

/// The space the traces of `target`'s moves lead to, when this member's
/// copy of the space it names holds it as a trace, in one of
/// `collections`: followed through each copy that holds a trace, up to
/// [`MAX_TRACES`] in a row, as a reference resolves. `None` when the
/// copy holds no trace, or the traces do not end within the limit.
fn led_to(
    inner: &Inner,
    collections: &BTreeSet<String>,
    target: &Reference,
) -> Result<Option<CoreSpaceId>, Error> {
    let id: CoreObjectId = target.id.0;
    let mut at = target.space.0;
    for followed in 0..=MAX_TRACES {
        let mut moved = None;
        if inner.spaces.contains_key(&at) {
            for collection in collections {
                if let Some(object) = Object::read(inner, at, collection, id)? {
                    moved = object.moved_to();
                    break;
                }
            }
        }
        match moved {
            Some(to) if followed < MAX_TRACES => at = to.0,
            Some(_) => return Ok(None),
            None if followed == 0 => return Ok(None),
            None => return Ok(Some(at)),
        }
    }
    Ok(None)
}
