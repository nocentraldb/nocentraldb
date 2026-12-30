//! The stored files of a move (RFC 0022, "Moving and copying an object";
//! pm, 2026-12-22, NOC-954): which files the moved objects hold, the
//! relay's copy of each into the new space's store, which the move waits
//! for before anything is written, and this device's own copy of each file
//! it holds whole.

use std::collections::{BTreeMap, BTreeSet};

use ncdb_core::file_store::{CopyName, Local};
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

/// The name each copy of a move writes under, by its file; a file this
/// device does not hold whole has none.
pub(crate) type CopyNames = BTreeMap<FileId, CopyName>;

/// The store prepared for copying `files` from `old` into `new`, as the
/// move does once the relay copied them: the names of both spaces, and a
/// name of its own for the copy of each file this device holds whole,
/// made at once, as an add makes its file, so that a browser's store
/// writes it through its handle (NOC-853). Natively nothing is prepared
/// or made, and the names are drawn all the same.
pub(crate) async fn prepare_copies(
    old: &Space,
    new: CoreSpaceId,
    files: &BTreeSet<FileId>,
) -> Result<(crate::stored_file::Prepared, CopyNames), Error> {
    let from = old.id().0;
    let names = files
        .iter()
        .flat_map(|id| {
            let mut names = crate::stored_file::names_of(from, *id);
            names.extend(crate::stored_file::names_of(new, *id));
            names
        })
        .collect();
    let mut prepared = crate::stored_file::prepare(old.inner(), names).await?;
    let copies: CopyNames = {
        let inner = lock(old.inner());
        match &inner.files {
            None => BTreeMap::new(),
            Some(store) => files
                .iter()
                // A file the new space holds already needs no copy.
                .filter(|id| held_whole(&inner, store, from, **id))
                .filter(|id| store.local(new, **id).ok() != Some(Local::Here))
                .map(|id| (*id, store.copy_name(new)))
                .collect(),
        }
    };
    let made: Vec<String> = copies.values().map(|name| name.name().to_owned()).collect();
    prepared.also(made.clone()).await?;
    for name in &made {
        prepared.create(name).await?;
    }
    Ok((prepared, copies))
}

/// Whether this device holds the file `id` of `space` whole, with its row.
fn held_whole(
    inner: &Inner,
    store: &crate::stored_file::Store,
    space: CoreSpaceId,
    id: FileId,
) -> bool {
    matches!(inner.view.stored_file(space, id), Ok(Some(_)))
        && store.local(space, id).ok() == Some(Local::Here)
}

/// Copies each of `files` this device holds whole from the store of `old`
/// into the new space's, where the relay holds it committed (pm,
/// 2026-12-22, NOC-954), under the name `names` drew for it; a file it
/// does not hold, or has no name for, reads `remote` there.
pub(crate) fn copy_here(
    inner: &mut Inner,
    old: CoreSpaceId,
    files: &BTreeSet<FileId>,
    names: &CopyNames,
) -> Result<(), Error> {
    for id in files {
        // A file with no name is not copied here: it came whole only after
        // the move prepared its names, or the new space holds it already.
        // The relay holds it there, so it reads `remote` until it loads.
        let Some(name) = names.get(id) else { continue };
        let held = match &inner.files {
            Some(store) => held_whole(inner, store, old, *id),
            None => false,
        };
        let Inner {
            files: Some(store),
            view,
            ..
        } = inner
        else {
            return Ok(());
        };
        if held {
            store
                .copy_as(view, old, *id, name)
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
