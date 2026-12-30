//! The stored files of a move (RFC 0022, "Moving and copying an object";
//! pm, 2026-12-22, NOC-954): which files the moved objects hold, the
//! relay's copy of each into the new space's store, which the move waits
//! for before anything is written, and this device's own copy of each file
//! it holds whole.

use std::collections::BTreeSet;

use ncdb_core::ids::{ObjectId as CoreObjectId, SpaceId as CoreSpaceId};
use ncdb_core::sealed_file::FileId;

use crate::db::{Inner, lock};
use crate::error::{Error, ErrorCode, storage};
use crate::file_copies::CopyWanted;
use crate::object::Object;
use crate::space::Space;
use crate::value::Value;

/// The stored files `object` holds.
pub(crate) fn stored_files(object: &Object) -> Vec<FileId> {
    object
        .fields()
        .values()
        .flatten()
        .filter_map(|value| crate::File::try_from(value).ok())
        .map(|file| file.file_id())
        .collect()
}

/// Whether `object` holds a stored file.
pub(crate) fn holds_stored_file(object: &Object) -> bool {
    object
        .fields()
        .iter()
        .any(|(_, value)| value.as_ref().is_some_and(Value::is_stored_file))
}

/// Has the relay copy each of `files` from the store of `old` into that of
/// `destination`, and waits for every copy. The session asks for them one
/// after another (`sync::session::copies`). Copies the relay made stay
/// when one fails: a move asked again finds them there, and the relay
/// charges a file once.
pub(crate) async fn copy_files(
    old: &Space,
    destination: &Space,
    files: &BTreeSet<FileId>,
) -> Result<(), Error> {
    if files.is_empty() {
        return Ok(());
    }
    let (from, to) = (old.id().0, destination.id().0);
    let waits = {
        let mut inner = lock(old.inner());
        let unavailable = |text: &str| Err(Error::new(ErrorCode::Unavailable, text));
        match inner.sync.as_ref().map(|sync| sync.connection) {
            Some(crate::sync::Connection::Connected) => {}
            Some(_) => return unavailable(crate::texts::error::MOVE_FILES_OFFLINE),
            None => return unavailable(crate::texts::error::MOVE_FILES_NEED_RELAY),
        }
        let mut waits = Vec::with_capacity(files.len());
        for id in files {
            let (wanted, wait) = CopyWanted::new(from, to, *id);
            inner.loads.copies.push(wanted);
            waits.push(wait);
        }
        crate::sync::wake(&inner);
        waits
    };
    // A move dropped here drops its waits: the session asks for none of
    // its copies that are still to come.
    for wait in waits {
        match wait.await {
            Ok(Ok(())) => {}
            Ok(Err((code, message))) => return Err(Error::new(code, message)),
            Err(_) => {
                return Err(Error::new(
                    ErrorCode::Unavailable,
                    crate::texts::error::MOVE_FILES_CLOSED,
                ));
            }
        }
    }
    Ok(())
}

/// Copies each of `files` this device holds whole from the store of `old`
/// into that of `new`, where the relay holds it committed (pm, 2026-12-22,
/// NOC-954); a file it does not hold reads `remote` there.
pub(crate) fn copy_here(
    inner: &mut Inner,
    old: CoreSpaceId,
    new: CoreSpaceId,
    files: &BTreeSet<FileId>,
) -> Result<(), Error> {
    let Inner {
        files: store, view, ..
    } = inner;
    let Some(store) = store else { return Ok(()) };
    for id in files {
        let recorded = matches!(view.stored_file(old, *id), Ok(Some(_)));
        if recorded && store.local(old, *id).ok() == Some(ncdb_core::file_store::Local::Here) {
            store
                .copy(view, old, new, *id)
                .map_err(crate::stored_file::store_error)?;
        }
    }
    Ok(())
}

/// Refuses a move of `object` into `space` when the copy of `space`
/// already holds the object, as after a move back, and it has a written
/// stored-file field: refused before any copy, until a move back writes
/// only the difference (pm, 2026-12-22, NOC-954; NOC-581).
pub(crate) fn back_without_stored_file(
    inner: &Inner,
    space: CoreSpaceId,
    object: &Object,
    id: CoreObjectId,
) -> Result<(), Error> {
    let held = inner
        .view
        .get(space, object.collection(), id)
        .map_err(storage)?;
    if held.is_none() {
        return Ok(());
    }
    let written = object
        .fields()
        .iter()
        .find(|(_, value)| value.as_ref().is_some_and(Value::is_stored_file));
    match written {
        Some((name, _)) => Err(Error::new(
            ErrorCode::NotAllowed,
            crate::texts::error::move_stored_file_back_later(object.id(), name),
        )),
        None => Ok(()),
    }
}
