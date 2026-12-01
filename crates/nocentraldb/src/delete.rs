//! Deleting a closed database natively (RFC 0009, "Deleting a database";
//! NOC-531): the files the SDK keeps in the database's directory, and its
//! keys, in the platform keystore or in the key file the app names.
//!
//! A database open in this process is never deleted: every database
//! opened at a path holds its directory in [`OPEN`] until it closes, and a
//! delete holds the whole registry while it runs, so no open slips in
//! between the check and the delete. A database another process has open
//! is not seen: native databases hold no lock across processes.
//!
//! A database that reached a relay and holds changes no relay confirmed is
//! refused with `InvalidValue`, unless the app discards them: they exist
//! only on this device (GENESIS.md, principle 3). One that never reached a
//! relay is deleted with whatever it holds, as a failed import needs.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use crate::error::{Error, ErrorCode, storage};
use crate::keys::{self, SecretStore};

/// How a database is deleted.
#[derive(Clone, Debug, Default)]
pub(crate) struct Deleting {
    /// Deletes it even when it holds changes no relay confirmed.
    pub(crate) discard_unconfirmed: bool,
    /// The key file its keys are in, which is deleted with it; without
    /// one, its keystore entry is.
    pub(crate) key_file: Option<PathBuf>,
}

/// What gives the keystore the database's keys are in.
pub(crate) type Store<'a> = dyn Fn() -> Result<Box<dyn SecretStore>, keyring_core::Error> + 'a;

/// The directories of the databases open in this process, canonical, each
/// with how many times it is open.
static OPEN: Mutex<BTreeMap<PathBuf, usize>> = Mutex::new(BTreeMap::new());

fn open() -> MutexGuard<'static, BTreeMap<PathBuf, usize>> {
    OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A database's directory held open until this is dropped.
pub(crate) struct Held(PathBuf);

impl Drop for Held {
    fn drop(&mut self) {
        let mut open = open();
        if let Some(count) = open.get_mut(&self.0) {
            *count -= 1;
            if *count == 0 {
                open.remove(&self.0);
            }
        }
    }
}

/// Holds the database at `key` open, as a browser database's path is.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn hold(key: PathBuf) -> Held {
    *open().entry(key.clone()).or_default() += 1;
    Held(key)
}

/// `InvalidValue` when the database at `key` is open in this process.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn ensure_closed(key: &Path) -> Result<(), Error> {
    closed(&open(), key)
}

fn closed(open: &BTreeMap<PathBuf, usize>, key: &Path) -> Result<(), Error> {
    match open.contains_key(key) {
        true => Err(Error::new(
            ErrorCode::InvalidValue,
            crate::texts::error::DELETE_DATABASE_OPEN,
        )),
        false => Ok(()),
    }
}

/// Creates the directory `dir` and holds it open, after any delete that
/// runs now.
pub(crate) fn create_and_hold(dir: &Path) -> Result<Held, Error> {
    let mut open = open();
    std::fs::create_dir_all(dir)
        .map_err(|error| keys::io(crate::texts::part::DATABASE_DIRECTORY_UNCREATABLE, &error))?;
    let dir = PathBuf::from(keys::store::user(dir)?);
    *open.entry(dir.clone()).or_default() += 1;
    Ok(Held(dir))
}

/// Deletes the closed database in `dir` as `how` says: first its files,
/// then its keys. A database that does not exist resolves, and what is
/// left of it, such as a keystore entry whose directory is gone, is
/// deleted. Without a key file, no keystore reachable is
/// `KeyStoreUnavailable`, and nothing is deleted.
pub(crate) fn delete_at(dir: &Path, how: &Deleting, store: &Store<'_>) -> Result<(), Error> {
    let store = match how.key_file {
        Some(_) => None,
        None => Some(store().map_err(keys::store::unavailable)?),
    };
    let open = open();
    let user = user(dir)?;
    closed(&open, Path::new(&user))?;
    let file = dir.join(crate::db::DATABASE_FILE);
    let exists = file
        .try_exists()
        .map_err(|error| keys::io(crate::texts::part::DATABASE_FILE_NOT_FOUND, &error))?;
    if exists && !how.discard_unconfirmed {
        let state = ncdb_core::view::relay_state_at(&file).map_err(storage)?;
        if state.reached && state.unconfirmed > 0 {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::delete_database_unconfirmed(state.unconfirmed),
            ));
        }
    }
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut name = file.clone().into_os_string();
        name.push(suffix);
        remove(Path::new(&name), crate::texts::part::DATABASE_FILE_UNDELETABLE)?;
    }
    // The directory goes when the SDK's files were all it held.
    let _ = std::fs::remove_dir(dir);
    match (&how.key_file, store) {
        (Some(key_file), _) => remove(key_file, crate::texts::part::KEY_FILE_UNDELETABLE),
        (None, Some(store)) => store.delete(&user),
        (None, None) => unreachable!("without a key file, the keystore was reached"),
    }
}

/// The keystore user of the database in `dir`: its canonical path, or,
/// when the directory is gone, its parent's canonical path and its name,
/// where an entry left behind is found.
fn user(dir: &Path) -> Result<String, Error> {
    if dir.exists() {
        return keys::store::user(dir);
    }
    let absolute = std::path::absolute(dir)
        .map_err(|error| keys::io(crate::texts::part::DATABASE_DIRECTORY_NOT_FOUND, &error))?;
    let canonical = match (absolute.parent(), absolute.file_name()) {
        (Some(parent), Some(name)) => match parent.canonicalize() {
            Ok(parent) => parent.join(name),
            Err(_) => absolute,
        },
        _ => absolute,
    };
    Ok(canonical.to_string_lossy().into_owned())
}

/// Removes the file at `path`, when there is one.
fn remove(path: &Path, what: &str) -> Result<(), Error> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(keys::io(what, &error)),
    }
}
