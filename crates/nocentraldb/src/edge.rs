//! Edge collections in a write (RFC 0018, "Unique per pair"): an edge's
//! object id derives from its ends, so creating an edge that exists finds
//! the same object, and its ends never change.
//!
//! - [`id`] is the derivation: the first 16 bytes of SHA-256 of
//!   `"nocentraldb/edge"`, the collection's name as its UTF-8 bytes, and
//!   each end's 16-byte space id and 16-byte object id, in the order of
//!   `edge` in the lock, with nothing between them, as the account space
//!   derives its records' ids (RFC 0010).
//! - [`derive`] gives the id of a create from the values it writes.
//! - [`no_end`] refuses an update that writes an end.
//! - [`again`] turns the create of an edge the copy already holds into
//!   writes of the fields that differ, and a restore when the copy holds it
//!   deleted.

use ncdb_core::ids::{ObjectId as CoreObjectId, SpaceId as CoreSpaceId};
use ncdb_core::view::Model;
use sha2::{Digest, Sha256};

use crate::error::{Error, ErrorCode};
use crate::object::Object;
use crate::value::{Repr, Value};

/// The context string of an edge's id.
const CONTEXT: &[u8] = b"nocentraldb/edge";

/// The id of the edge of `collection` whose ends name these targets, in
/// the order of `edge` in the lock.
pub(crate) fn id(collection: &str, ends: [(CoreSpaceId, CoreObjectId); 2]) -> CoreObjectId {
    let mut hash = Sha256::new();
    hash.update(CONTEXT);
    hash.update(collection.as_bytes());
    for (space, object) in ends {
        hash.update(space.0);
        hash.update(object.0);
    }
    let digest = hash.finalize();
    CoreObjectId(digest[..16].try_into().expect("16 of 32 bytes"))
}

/// The target a written end names: a reference, or a bare object id,
/// which names `space`, the edge's own space (RFC 0018, "One function, two
/// cases").
fn target(value: &Value, space: Option<CoreSpaceId>) -> Option<(CoreSpaceId, CoreObjectId)> {
    match &value.0 {
        Repr::Ref(reference) => Some((reference.space.0, reference.id.0)),
        Repr::Id(id) => Some((space?, id.0)),
        _ => None,
    }
}

/// The id of a create of `collection` with `values` in `space`: `None`
/// when the collection is no edge, the derived id when it is, and
/// `InvalidValue` naming the end when an end is not given as a reference
/// or an object id.
pub(crate) fn derive(
    model: &Model,
    collection: &str,
    values: &[(String, Value)],
    space: Option<CoreSpaceId>,
) -> Result<Option<CoreObjectId>, Error> {
    let Some(ends) = model.edges.get(collection) else {
        return Ok(None);
    };
    let end = |name: &String| {
        values
            .iter()
            .rev()
            .find(|(field, _)| field == name)
            .and_then(|(_, value)| target(value, space))
            .ok_or_else(|| {
                Error::new(
                    ErrorCode::InvalidValue,
                    crate::texts::error::edge_end_not_given(collection, name),
                )
            })
    };
    Ok(Some(id(collection, [end(&ends[0])?, end(&ends[1])?])))
}

/// Refuses an update of `collection` that writes one of its ends, with
/// `NotAllowed`: an edge to another target is another edge.
pub(crate) fn no_end(
    model: &Model,
    collection: &str,
    values: &[(String, Value)],
) -> Result<(), Error> {
    let Some(ends) = model.edges.get(collection) else {
        return Ok(());
    };
    match values.iter().find(|(name, _)| ends.contains(name)) {
        Some((end, _)) => Err(Error::new(
            ErrorCode::NotAllowed,
            crate::texts::error::edge_end_updated(collection, end),
        )),
        None => Ok(()),
    }
}

/// What the create of an edge with `values` writes when the copy holds
/// the edge as `held`: whether to restore it, and the values that differ
/// from what the copy reads, without the ends, which the id already
/// matches.
pub(crate) fn again(
    model: &Model,
    collection: &str,
    held: &Object,
    values: Vec<(String, Value)>,
) -> (bool, Vec<(String, Value)>) {
    let ends = &model.edges[collection];
    let differ = values
        .into_iter()
        .filter(|(name, value)| {
            !ends.contains(name) && held.fields().get(name).and_then(Option::as_ref) != Some(value)
        })
        .collect();
    (held.deleted(), differ)
}

/// What a second create of an edge in one write writes: the values
/// without the ends, which the first create already wrote.
pub(crate) fn again_in_write(
    model: &Model,
    collection: &str,
    values: Vec<(String, Value)>,
) -> Vec<(String, Value)> {
    let ends = &model.edges[collection];
    values
        .into_iter()
        .filter(|(name, _)| !ends.contains(name))
        .collect()
}

/// The id the edge `object` takes in the new space of a move of the
/// objects `moved` from `old` to `new` (Carsten, 2026-11-29, NOC-622 Q1 A):
/// when the move writes an end with the new space, because its target in
/// `old` moves along, the id those ends derive in `new`; otherwise, and for
/// an object of any other collection, its own id. The trace in `old` keeps
/// the old id.
pub(crate) fn moved_id(
    model: &Model,
    object: &Object,
    moved: &std::collections::BTreeSet<CoreObjectId>,
    (old, new): (CoreSpaceId, CoreSpaceId),
) -> CoreObjectId {
    let own = object.id().0;
    let Some(ends) = model.edges.get(object.collection()) else {
        return own;
    };
    let mut rewritten = false;
    let mut targets = Vec::with_capacity(2);
    for end in ends {
        let value = object.fields().get(end).and_then(Option::as_ref);
        let Some(mut at) = value.and_then(|value| target(value, Some(old))) else {
            return own;
        };
        if at.0 == old && moved.contains(&at.1) {
            at.0 = new;
            rewritten = true;
        }
        targets.push(at);
    }
    match rewritten {
        true => id(object.collection(), [targets[0], targets[1]]),
        false => own,
    }
}

/// The ends of the copy of the edge `object` in the ad-hoc space `ad_hoc`,
/// in the order of `edge` in the lock, where `copies` maps each copied
/// source, by its space and id, to its copy (Carsten, 2026-11-29, NOC-622
/// Q4 A): the copies when both ends were copied, the sources when neither
/// was. `None` when only one end was copied, or an end is not set, and for
/// an object of any other collection: such a copy keeps a fresh id, and
/// its ends are not copied.
pub(crate) fn copied_ends(
    model: &Model,
    object: &Object,
    copies: &std::collections::BTreeMap<(CoreSpaceId, CoreObjectId), CoreObjectId>,
    ad_hoc: CoreSpaceId,
) -> Option<[(CoreSpaceId, CoreObjectId); 2]> {
    let ends = model.edges.get(object.collection())?;
    let space = object.space().0;
    let source = |end: &String| {
        let value = object.fields().get(end)?.as_ref()?;
        target(value, Some(space))
    };
    let sources = [source(&ends[0])?, source(&ends[1])?];
    match sources.map(|end| copies.get(&end).copied()) {
        [Some(first), Some(second)] => Some([(ad_hoc, first), (ad_hoc, second)]),
        [None, None] => Some(sources),
        _ => None,
    }
}
