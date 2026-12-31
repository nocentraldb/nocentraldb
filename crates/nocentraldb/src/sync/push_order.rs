//! How far a push of a space goes while a stored file waits (RFC 0022,
//! "Without a relay"; NOC-1097): changes go up in local order, and each
//! only once its own file went up, so a push stops before the first change
//! that names a file not up yet. An earlier change does not wait for a
//! later one's file.
//!
//! The changes are read from the log itself, as the push sends them, not
//! from the view's `file_references`: a move removes an object's rows
//! there, and a personal value whose key the view does not hold gives
//! none. What the push cannot read counts as naming a file that waits: a
//! change it cannot open, an operation on a field the model does not know,
//! a personal stored-file field, whose value is sealed, a plugin field,
//! whose value only its plugin reads, and a reference that does not
//! decode. So the bound can only come too early, never too late: a change
//! whose file waits never goes up before it.

use std::collections::BTreeSet;

use ncdb_core::basic::Kind;
use ncdb_core::field_op::{Encoding, Origin};
use ncdb_core::file_reference::FileReference;
use ncdb_core::ids::SpaceId;
use ncdb_core::receive::Checks;
use ncdb_core::sealed_file::FileId;
use ncdb_core::view::{Error as ViewError, Field};

use super::wire;
use crate::db::Inner;

/// The local position of the last change of `space`, after `after` and up
/// to `through`, that a push sends while the files `waiting` are not up:
/// the one before the first change that names one of them, or that the
/// push cannot read; `through` when there is none.
pub(super) fn last_pushable(
    inner: &mut Inner,
    space: SpaceId,
    after: u64,
    through: u64,
    waiting: &BTreeSet<FileId>,
) -> Result<u64, ViewError> {
    if waiting.is_empty() {
        return Ok(through);
    }
    let mut at = after;
    loop {
        let read = inner
            .view
            .unconfirmed_to_push(space, at, through, wire::MAX_PUSH)?;
        let last = read.len() < wire::MAX_PUSH;
        for (position, change) in read {
            if names_one_of(inner, space, &change, waiting) {
                return Ok(position.saturating_sub(1).max(after));
            }
            at = position;
        }
        if last {
            return Ok(through);
        }
    }
}

/// Whether `change` of `space` names one of the files `waiting`, or holds
/// something the push cannot read.
fn names_one_of(
    inner: &Inner,
    space: SpaceId,
    change: &ncdb_core::change::Change,
    waiting: &BTreeSet<FileId>,
) -> bool {
    let Some(state) = inner.spaces.get(&space) else {
        return true;
    };
    let Ok(payload) = state.checks.open_folded(change) else {
        return true;
    };
    let author = change.header().author;
    (0..).zip(&payload.operations).any(|(position, operation)| {
        let Some(name) = operation.field.as_deref() else {
            return false;
        };
        match inner.model.field(&operation.collection, name) {
            None | Some(Field::Plugin(..)) => true,
            Some(Field::Basic(field_type)) if field_type.kind == Kind::StoredFile => {
                if inner.model.person(&operation.collection, name).is_some() {
                    return true;
                }
                let origin = Origin {
                    id: change.operation_id(position),
                    author,
                    stamp: payload.clock,
                };
                match field_type.decode(operation, origin) {
                    Ok(write) if write.value == ncdb_core::cbor::Value::Null => false,
                    Ok(write) => FileReference::from_value(&write.value)
                        .map_or(true, |reference| waiting.contains(&reference.id)),
                    Err(_) => true,
                }
            }
            // A set of stored files: its elements are not read here.
            Some(Field::Set(set)) => set.kind == Kind::StoredFile,
            Some(_) => false,
        }
    })
}
