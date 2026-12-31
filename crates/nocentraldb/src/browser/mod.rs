//! The database in the browser (RFC 0006, "The browser"; NOC-175, as the
//! owner decided NOC-231): on the Origin Private File System, through the
//! core's `opfs-sahpool` VFS, in a dedicated Web Worker.
//!
//! [`place_with`] prepares the database named `name`: the file
//! `/<name>/nocentraldb.sqlite` in the pool, as a native database is
//! `nocentraldb.sqlite` in its directory, with two slots reserved for it
//! and its journal; its keys from IndexedDB under the same name, new ones
//! only for a database that did not exist (`keys::browser`); and how
//! durable the copy is. A name is 1 to 64 characters of `a`–`z`, `0`–`9`,
//! `-` and `_`. Where OPFS is missing, as in a private window of Firefox or
//! WebKit, the open fails with `StorageUnavailable`: a copy in memory would
//! live only as long as the tab that owns it, and go with that tab
//! (Carsten, 2026-11-16, NOC-347). The pool covers the whole origin, so an
//! open whose pool another database's worker holds, in this tab or
//! another, fails with `StorageFailed`, naming that database when its
//! worker's Web Lock says which (NOC-1032).

#[cfg(test)]
mod tests;

pub(crate) mod open;
pub(crate) use open::open;

use js_sys::{Promise, Reflect};
use ncdb_core::view::browser::{InstallError, Storage as Vfs, exists, install, remove, reserve};
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;

use crate::durability::Storage;
use crate::error::{Error, ErrorCode};
use crate::keys::Keys;
pub(crate) use crate::keys::browser::Lost;
use crate::keys::browser::load_or_create;

/// The file of a database, inside its name's directory, as natively.
const FILE: &str = "nocentraldb.sqlite";
/// The pool slots a database takes: its file and its rollback journal.
const SLOTS: usize = 2;
/// The longest name a database may have.
const LONGEST: usize = 64;

/// A database prepared at its name: where its view opens, its keys, and
/// how durable its copy is.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct Placed {
    /// The path of its file, in the VFS `install` made the default.
    pub(crate) path: String,
    /// The member's keys.
    pub(crate) keys: Keys,
    /// Where the copy is stored.
    pub(crate) storage: Storage,
    /// The database's name, under which IndexedDB keeps its keys.
    pub(crate) name: String,
    /// Whether the keys were drawn new for this open.
    pub(crate) drawn: bool,
}

/// Whether `name` may name a database: 1 to 64 characters of `a`–`z`,
/// `0`–`9`, `-` and `_`, since it becomes a path on OPFS and the name of
/// an IndexedDB database. Another is refused with `InvalidValue`.
pub(crate) fn valid_name(name: &str) -> Result<(), Error> {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_';
    match !name.is_empty() && name.len() <= LONGEST && name.chars().all(allowed) {
        true => Ok(()),
        false => Err(Error::new(
            ErrorCode::InvalidValue,
            crate::texts::error::DATABASE_NAME,
        )),
    }
}

/// Gives the pool's OPFS handles back before the worker ends (NOC-352);
/// whether they are free. Every database of the worker must be closed.
pub(crate) fn release() -> bool {
    ncdb_core::view::browser::release().is_ok()
}

/// Prepares the database named `name` in this dedicated worker: installs
/// the VFS, reserves its slots, and takes its keys from IndexedDB. Where
/// OPFS is missing it refuses with `StorageUnavailable`, before it creates
/// keys.
#[cfg(test)]
pub(crate) async fn place(name: &str, new: impl FnOnce() -> Keys) -> Result<Placed, Error> {
    place_with(name, Lost::OpenEmpty, new).await
}

/// Prepares the database named `name` as [`place`] does; keys kept in
/// IndexedDB for a database whose file is gone are refused with
/// `StorageLost`, or open an empty copy, as `lost` says.
pub(crate) async fn place_with(
    name: &str,
    lost: Lost,
    new: impl FnOnce() -> Keys,
) -> Result<Placed, Error> {
    valid_name(name)?;
    match place_on_opfs(name, lost, new).await {
        Err(Refused::Install(error)) => Err(refused_at(name, error).await),
        Err(Refused::Other(error)) => Err(error),
        Ok(placed) => Ok(placed),
    }
}

/// Why [`place_on_opfs`] failed: the pool refused, or anything else.
enum Refused {
    Install(InstallError),
    Other(Error),
}

impl From<Error> for Refused {
    fn from(error: Error) -> Self {
        Refused::Other(error)
    }
}

/// [`place_with`] after the name's check.
async fn place_on_opfs(
    name: &str,
    lost: Lost,
    new: impl FnOnce() -> Keys,
) -> Result<Placed, Refused> {
    if install().await.map_err(Refused::Install)? == Vfs::Memory {
        return Err(Refused::Other(Error::new(
            ErrorCode::StorageUnavailable,
            crate::texts::error::NO_PERSISTENT_STORAGE,
        )));
    }
    ncdb_core::open_marks::mark("place.install");
    let path = format!("/{name}/{FILE}");
    let existed = exists(&path).await.map_err(Refused::Install)?;
    ncdb_core::open_marks::mark("place.exists");
    reserve(SLOTS).await.map_err(Refused::Install)?;
    ncdb_core::open_marks::mark("place.reserve");
    let keys = load_or_create(name, existed, lost, new).await?;
    ncdb_core::open_marks::mark("place.keys");
    let storage = match persisted().await {
        true => Storage::Persistent,
        false => Storage::BestEffort,
    };
    Ok(Placed {
        path,
        keys,
        storage,
        name: name.to_owned(),
        drawn: false,
    })
}

/// Whether the browser keeps this origin's storage persistent: the
/// worker's `navigator.storage.persisted()`. The page asks for it, since a
/// worker cannot (RFC 0006, "What the SDK reports"); `false` when the
/// browser does not say.
pub(crate) async fn persisted() -> bool {
    let call = || -> Option<Promise> {
        let navigator = Reflect::get(&js_sys::global(), &JsValue::from_str("navigator")).ok()?;
        let storage = Reflect::get(&navigator, &JsValue::from_str("storage")).ok()?;
        let persisted = Reflect::get(&storage, &JsValue::from_str("persisted")).ok()?;
        let promise = js_sys::Function::from(persisted).call0(&storage).ok()?;
        Some(Promise::from(promise))
    };
    match call() {
        Some(promise) => JsFuture::from(promise)
            .await
            .ok()
            .and_then(|answer| answer.as_bool())
            .unwrap_or(false),
        None => false,
    }
}

/// What a failure of the VFS means for the open of `name`, as [`refused`]
/// says. When the browser refused a handle because another worker holds
/// it, and the browser's Web Locks show another database of this origin
/// open, it names that database instead (NOC-1032).
async fn refused_at(name: &str, error: InstallError) -> Error {
    let other = match error.handle_taken() {
        true => other_open(name).await,
        false => None,
    };
    named(error, other)
}

/// The refusal `error`, naming the database `other` of this origin only
/// when the browser refused a handle another worker holds: any other
/// refusal, such as a full quota, keeps the browser's reason, whichever
/// database is open beside it.
fn named(error: InstallError, other: Option<String>) -> Error {
    match (error.handle_taken(), other) {
        (true, Some(other)) => Error::new(
            ErrorCode::StorageFailed,
            crate::texts::error::database_other_open(other),
        ),
        _ => refused(error),
    }
}

/// Another database of this origin that a worker holds open: the worker of
/// each open database holds the Web Lock `nocentraldb/<name>/worker`
/// (packages/sdk/src/worker.ts). `None` when no other one holds it, or the
/// browser does not say.
async fn other_open(name: &str) -> Option<String> {
    let navigator = Reflect::get(&js_sys::global(), &JsValue::from_str("navigator")).ok()?;
    let locks = Reflect::get(&navigator, &JsValue::from_str("locks")).ok()?;
    let query = Reflect::get(&locks, &JsValue::from_str("query")).ok()?;
    let promise = js_sys::Function::from(query).call0(&locks).ok()?;
    let snapshot = JsFuture::from(Promise::from(promise)).await.ok()?;
    let held = Reflect::get(&snapshot, &JsValue::from_str("held")).ok()?;
    other_of(
        name,
        js_sys::Array::from(&held).iter().filter_map(|lock| {
            Reflect::get(&lock, &JsValue::from_str("name"))
                .ok()?
                .as_string()
        }),
    )
}

/// The first of the held lock names `held` that names another database's
/// worker than `name`'s.
fn other_of(name: &str, held: impl IntoIterator<Item = String>) -> Option<String> {
    held.into_iter().find_map(|lock| {
        let other = lock.strip_prefix("nocentraldb/")?.strip_suffix("/worker")?;
        (other != name && valid_name(other).is_ok()).then(|| other.to_owned())
    })
}

/// What a failure of the VFS means for the open: outside a dedicated
/// worker, `InvalidValue`; on OPFS, `StorageFailed`, because another tab
/// holds the database or another database of this origin holds the pool.
fn refused(error: InstallError) -> Error {
    match error {
        InstallError::NotInWorker => Error::new(
            ErrorCode::InvalidValue,
            crate::texts::error::OPEN_OUTSIDE_WORKER,
        ),
        error => Error::new(
            ErrorCode::StorageFailed,
            crate::texts::error::database_held(error),
        ),
    }
}

/// Deletes the closed database `name` in this dedicated worker (RFC 0009,
/// "Deleting a database"; NOC-531): its file and journal on OPFS, then its
/// keys in IndexedDB. One this worker has open is `InvalidValue`; the page
/// sees to it that no other tab owns it. One that reached a relay and holds
/// changes no relay confirmed is `InvalidValue` too, unless
/// `discard_unconfirmed`; either way nothing is deleted. A database that
/// does not exist resolves, and what is left of it, such as its keys after
/// the browser dropped its files, is deleted.
pub(crate) async fn delete(name: &str, discard_unconfirmed: bool) -> Result<(), Error> {
    valid_name(name)?;
    let path = format!("/{name}/{FILE}");
    crate::delete::ensure_closed(std::path::Path::new(&path))?;
    let on_opfs = match install().await {
        Ok(vfs) => vfs == Vfs::Opfs,
        Err(error) => return Err(refused_at(name, error).await),
    };
    if on_opfs && exists(&path).await.map_err(refused)? {
        if !discard_unconfirmed {
            let state = ncdb_core::view::relay_state_at(std::path::Path::new(&path))
                .map_err(crate::error::storage)?;
            if state.reached && state.unconfirmed > 0 {
                return Err(Error::new(
                    ErrorCode::InvalidValue,
                    crate::texts::error::delete_database_unconfirmed(state.unconfirmed),
                ));
            }
        }
        remove(&path).await.map_err(refused)?;
        remove(&format!("{path}-journal")).await.map_err(refused)?;
    }
    crate::keys::browser::indexeddb::delete_database(name).await
}
