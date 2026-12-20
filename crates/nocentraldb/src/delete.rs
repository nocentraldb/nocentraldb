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

/// The options of [`delete_database_with`]: whether changes no relay
/// confirmed may be lost, and the key file the database's keys are in.
#[derive(Clone, Debug, Default)]
pub struct DeleteDatabase {
    /// Deletes the database even when it reached a relay and holds changes
    /// no relay confirmed: they exist only on this device, and are lost.
    pub discard_unconfirmed: bool,
    /// The key file the database's keys are in, as
    /// [`OpenOptions::key_file`](crate::OpenOptions::key_file) named it,
    /// which is deleted with the database. Without it, the database's
    /// entry in the platform keystore is deleted.
    pub key_file: Option<PathBuf>,
}

/// The options of a delete, as the SDK passes them around.
pub(crate) type Deleting = DeleteDatabase;

/// Deletes the closed database in the directory `path` with its keys
/// (RFC 0009, "Deleting a database"): the files the SDK keeps there and
/// its entry in the platform keystore. A database that never reached a
/// relay, or whose changes a relay confirmed all, is deleted; one that
/// holds changes no relay confirmed fails with `InvalidValue`, and
/// [`delete_database_with`] discards them. A database open in this
/// process fails with `InvalidValue`; one another process has open is not
/// seen, and that process loses what it writes after. Without a reachable
/// keystore it fails with `KeyStoreUnavailable`, and with an entry the
/// keystore refuses to this build with `KeyStoreAccessDenied`. Either way nothing is
/// deleted when it fails. A database that does not exist resolves, and
/// what is left of it, such as a keystore entry, is deleted.
pub async fn delete_database(path: impl AsRef<Path>) -> Result<(), Error> {
    delete_database_with(path, DeleteDatabase::default()).await
}

/// Deletes the closed database in the directory `path` as
/// [`delete_database`] does, with `options`: discarding changes no relay
/// confirmed, and deleting the key file the keys are in.
pub async fn delete_database_with(
    path: impl AsRef<Path>,
    options: DeleteDatabase,
) -> Result<(), Error> {
    delete_at(path.as_ref(), &options, &keys::store::platform)
}

/// In a browser, on wasm32: deletes the closed database `name` that
/// [`OpenOptions::browser`](crate::OpenOptions::browser) opens, with its
/// keys (RFC 0009, "Deleting a database"): its file on OPFS and its key
/// records in IndexedDB. It follows [`delete_database`]'s rules: a database
/// that holds changes no relay confirmed fails with `InvalidValue`, and
/// [`delete_browser_database_with`] discards them; one this worker has
/// open fails with `InvalidValue`; one that does not exist resolves, and
/// what is left of it is deleted. It runs in a dedicated Web Worker. While
/// another tab of the origin holds the SDK's storage on OPFS it fails with
/// `StorageFailed`. Nothing is deleted when it fails.
#[cfg(target_arch = "wasm32")]
pub async fn delete_browser_database(name: &str) -> Result<(), Error> {
    delete_browser_database_with(name, DeleteDatabase::default()).await
}

/// In a browser, on wasm32: deletes the closed database `name` as
/// [`delete_browser_database`] does, with `options`. A browser database
/// keeps its keys in IndexedDB, so a `key_file` fails with `InvalidValue`.
#[cfg(target_arch = "wasm32")]
pub async fn delete_browser_database_with(
    name: &str,
    options: DeleteDatabase,
) -> Result<(), Error> {
    if options.key_file.is_some() {
        return Err(Error::new(
            ErrorCode::InvalidValue,
            crate::texts::error::DELETE_BROWSER_KEY_FILE,
        ));
    }
    let deleted = crate::browser::delete(name, options.discard_unconfirmed).await;
    release_if_idle();
    deleted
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
pub(crate) struct Held(PathBuf, Release);

/// Whether the last browser database a worker drops gives the SDK's
/// storage on OPFS back, so another tab of the origin can open (Carsten,
/// 2026-12-12, NOC-922 Q3 B).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) enum Release {
    /// It keeps the storage: a native database, or one the bridge opened,
    /// whose worker gives the storage back itself (NOC-352).
    Never,
    /// It gives the storage back: a browser database the Rust SDK opened.
    WhenIdle,
}

impl Held {
    /// The directory, canonical.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut open = open();
        if let Some(count) = open.get_mut(&self.0) {
            *count -= 1;
            if *count == 0 {
                open.remove(&self.0);
            }
        }
        if self.1 == Release::WhenIdle {
            release_when_idle(&open);
        }
    }
}

/// Holds the browser database at `key` open; `release` says what its last
/// drop does with the storage.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn hold(key: PathBuf, release: Release) -> Held {
    *open().entry(key.clone()).or_default() += 1;
    Held(key, release)
}

/// Gives the SDK's storage on OPFS back when this worker has no browser
/// database open (NOC-922 Q3 B): after the last one is dropped, after a
/// delete, and after an open that failed.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn release_if_idle() {
    release_when_idle(&open());
}

fn release_when_idle(open: &BTreeMap<PathBuf, usize>) {
    #[cfg(target_arch = "wasm32")]
    if open.is_empty() {
        crate::browser::release();
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = open;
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
    let dir = dir
        .canonicalize()
        .map_err(|error| keys::io(crate::texts::part::DATABASE_DIRECTORY_NOT_FOUND, &error))?;
    *open.entry(dir.clone()).or_default() += 1;
    Ok(Held(dir, Release::Never))
}

/// Deletes the closed database in `dir` as `how` says: first its files,
/// then its keys. A database that does not exist resolves, and what is
/// left of it, such as a keystore entry whose directory is gone, is
/// deleted. Without a key file, no keystore reachable is
/// `KeyStoreUnavailable`, an entry the keystore refuses to this build is
/// `KeyStoreAccessDenied`, and either way nothing is deleted.
pub(crate) fn delete_at(dir: &Path, how: &Deleting, store: &Store<'_>) -> Result<(), Error> {
    let store = match how.key_file {
        Some(_) => None,
        None => Some(store().map_err(keys::store::unavailable)?),
    };
    let open = open();
    let canonical = canonical(dir)?;
    closed(&open, &canonical)?;
    let user = canonical.to_string_lossy().into_owned();
    // An entry the keystore refuses to this build fails here, before any
    // file goes: it holds the only copy of the member key (RFC 0003, "The
    // member key"). The whole record is read because reading it is how the
    // keystore says whether this build may have the entry; deleting it, or
    // finding it by its attributes, would not ask.
    if let Some(store) = &store {
        store.get(&user)?;
    }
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
    // The stored files lie beside the database file, sealed (RFC 0022, "On
    // a member"). They go first, so that the database stays when they
    // cannot.
    let files = ncdb_core::file_store::layout::directory(&file);
    match std::fs::remove_dir_all(&files) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(keys::io(
                crate::texts::part::DATABASE_FILE_UNDELETABLE,
                &error,
            ));
        }
    }
    for suffix in ["-files.lock", "", "-wal", "-shm", "-journal"] {
        let mut name = file.clone().into_os_string();
        name.push(suffix);
        remove(
            Path::new(&name),
            crate::texts::part::DATABASE_FILE_UNDELETABLE,
        )?;
    }
    // The directory goes when the SDK's files were all it held.
    let _ = std::fs::remove_dir(dir);
    match (&how.key_file, store) {
        (Some(key_file), _) => remove(key_file, crate::texts::part::KEY_FILE_UNDELETABLE),
        (None, Some(store)) => store.delete(&user),
        (None, None) => unreachable!("without a key file, the keystore was reached"),
    }
}

/// The canonical path of the database in `dir`, or, when the directory is
/// gone, its parent's canonical path and its name. Spelled as a string, it
/// is the keystore user, where an entry left behind is found.
fn canonical(dir: &Path) -> Result<PathBuf, Error> {
    if dir.exists() {
        return dir
            .canonicalize()
            .map_err(|error| keys::io(crate::texts::part::DATABASE_DIRECTORY_NOT_FOUND, &error));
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
    Ok(canonical)
}

/// Removes the file at `path`, when there is one.
fn remove(path: &Path, what: &str) -> Result<(), Error> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(keys::io(what, &error)),
    }
}
