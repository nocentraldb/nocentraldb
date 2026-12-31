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

/// What one page of the scan found.
pub(super) enum Scan {
    /// The change at this position names a file that waits, or holds
    /// something the push cannot read: the push stops before it.
    Stop(u64),
    /// No change of the page does; the next page reads after this position.
    Next(u64),
    /// No change up to `through` does.
    Through,
}

/// Reads one page of the unconfirmed changes of `space` the push would
/// send, at most [`wire::MAX_PUSH`] of them after the local position `at`
/// and up to `through`, as the push itself reads them a page at a time:
/// where the first change that names one of the files `waiting` stands, or
/// where the next page starts. The caller takes the database's lock for
/// each page, so a long scan after a big import does not hold every read
/// of the app.
pub(super) fn scan_page(
    inner: &mut Inner,
    space: SpaceId,
    at: u64,
    through: u64,
    waiting: &BTreeSet<FileId>,
) -> Result<Scan, ViewError> {
    let read = inner
        .view
        .unconfirmed_to_push(space, at, through, wire::MAX_PUSH)?;
    let last = read.len() < wire::MAX_PUSH;
    let mut next = at;
    for (position, change) in read {
        if names_one_of(inner, space, &change, waiting) {
            return Ok(Scan::Stop(position));
        }
        next = position;
    }
    Ok(if last {
        Scan::Through
    } else {
        Scan::Next(next)
    })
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
        let Some(field) = inner.model.field(&operation.collection, name) else {
            return true;
        };
        match field {
            Field::Plugin(..) => true,
            Field::Basic(field_type) if field_type.kind == Kind::StoredFile => {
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
            Field::Set(set) => set.kind == Kind::StoredFile,
            // Neither holds a stored file. A field type that can must say
            // here how the push reads it.
            Field::Basic(_)
            | Field::Link(_)
            | Field::Links(_)
            | Field::Ref(_)
            | Field::Person(_) => false,
            // A rich-text document names a file only through an embed of
            // an object, whose own field holds the file.
            #[cfg(ncdb_rich_text)]
            Field::RichText(_) => false,
        }
    })
}
