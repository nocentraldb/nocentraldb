//! The view in a browser (RFC 0006, "The browser"): SQLite on the Origin
//! Private File System, through the `opfs-sahpool` VFS of
//! `sqlite-wasm-vfs`, in a dedicated Web Worker.
//!
//! The one asynchronous step is [`install`], once per worker: it makes
//! `opfs-sahpool` SQLite's default VFS. [`release`] gives the pool's OPFS
//! handles back before the worker ends, so that the next tab's worker can
//! take them at once (NOC-352). After it, [`View::open`] opens the
//! database at a path as it does natively, and every SQLite call is
//! synchronous inside the worker (RFC 0006, "The same fold code on every
//! target"). Where OPFS is missing, as in a private window of Firefox or
//! WebKit, SQLite's in-memory VFS stays the default and [`install`] says
//! so; the SDK then refuses to open the database with `storageUnavailable`
//! before it creates a key, so no browser app keeps a copy in memory
//! (RFC 0006, "What the SDK reports"; NOC-347).
//!
//! [`View::open`]: super::View::open

use std::fmt;

use crate::texts;
use sqlite_wasm_rs::WasmOsCallback;
use sqlite_wasm_rs::vfs::VfsFilesManager;
use sqlite_wasm_vfs::sahpool::{self, OpfsSAHError, OpfsSAHPoolCfg, OpfsSAHPoolUtil};
use wasm_bindgen::JsCast;
use web_sys::DedicatedWorkerGlobalScope;

/// Where the database of a view opened after [`install`] lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    /// On OPFS: the browser keeps it across page loads, until it evicts the
    /// origin's data (RFC 0006, "Durability of a browser copy").
    Opfs,
    /// In the worker's memory, gone when the worker ends: OPFS is missing,
    /// as in a private window of Firefox or WebKit. The SDK refuses to open
    /// a database here (`storageUnavailable`).
    Memory,
}

/// Why [`install`] failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum InstallError {
    /// The code runs outside a dedicated Web Worker, where OPFS
    /// synchronous access handles never exist (RFC 0006, "The browser").
    NotInWorker,
    /// OPFS exists, and the pool on it could not be opened: for example,
    /// another tab's worker holds it (RFC 0006, "The browser").
    Opfs(OpfsSAHError),
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstallError::NotInWorker => f.write_str(texts::VIEW_NOT_IN_WORKER),
            InstallError::Opfs(error) => f.write_str(&texts::view_opfs(error)),
        }
    }
}

impl std::error::Error for InstallError {}

impl InstallError {
    /// Whether the browser refused a sync access handle of the pool because
    /// another worker holds it, as when another database of the origin is
    /// open (NOC-1032): the File System standard's `NoModificationAllowedError`,
    /// which Chromium and Firefox throw, and WebKit's `InvalidStateError`.
    /// Any other refusal, such as a full quota, is not.
    pub fn handle_taken(&self) -> bool {
        let InstallError::Opfs(OpfsSAHError::Opfs {
            operation, value, ..
        }) = self
        else {
            return false;
        };
        let name = js_sys::Reflect::get(value, &wasm_bindgen::JsValue::from_str("name"))
            .ok()
            .and_then(|name| name.as_string());
        taken(operation, name.as_deref())
    }
}

impl InstallError {
    /// A refusal of the browser at the step `operation`, with the exception
    /// `name` and `message`, as `sqlite-wasm-vfs` reports one: for the
    /// SDK's tests, which cannot make the browser refuse at will.
    #[doc(hidden)]
    pub fn refused_by_browser(operation: &'static str, name: &str, message: &str) -> Self {
        let error = js_sys::Error::new(message);
        error.set_name(name);
        InstallError::Opfs(OpfsSAHError::Opfs {
            operation,
            message: [name, ": ", message].concat(),
            value: error.into(),
        })
    }
}

/// The operation of `sqlite-wasm-vfs` that takes a file's sync access handle.
const ACQUIRE: &str = "acquire sync access handle";

/// Whether `operation` failing with the exception `name` means that another
/// worker holds the handle.
fn taken(operation: &str, name: Option<&str>) -> bool {
    operation == ACQUIRE
        && matches!(
            name,
            Some("NoModificationAllowedError" | "InvalidStateError")
        )
}

#[cfg(test)]
mod tests {
    use wasm_bindgen_test::wasm_bindgen_test as test;

    use super::taken;

    #[test]
    fn only_a_handle_another_worker_holds_counts_as_taken() {
        // Chromium and Firefox, then WebKit.
        assert!(taken(
            "acquire sync access handle",
            Some("NoModificationAllowedError")
        ));
        assert!(taken(
            "acquire sync access handle",
            Some("InvalidStateError")
        ));
        // A full quota, an unknown exception, or another step.
        assert!(!taken(
            "acquire sync access handle",
            Some("QuotaExceededError")
        ));
        assert!(!taken("acquire sync access handle", None));
        assert!(!taken("get OPFS root", Some("NoModificationAllowedError")));
        assert!(!taken("write file", Some("InvalidStateError")));
    }
}

/// Makes `opfs-sahpool` SQLite's default VFS in this worker, so that a
/// view opened afterwards lives on OPFS; a second call reuses the pool, and
/// takes its handles again after [`release`].
/// Where OPFS is missing, it leaves the in-memory VFS as the default and
/// returns [`Storage::Memory`], on which the SDK refuses to open
/// (RFC 0006, "What the SDK reports").
pub async fn install() -> Result<Storage, InstallError> {
    match pool().await? {
        Some(_) => Ok(Storage::Opfs),
        None => Ok(Storage::Memory),
    }
}

/// Gives the pool's OPFS handles back, so that another worker can open it
/// while this one still exists (NOC-352): WebKit frees the handles of a
/// worker it ends only when the page that started it runs again, which a
/// frozen page does not. Every view must be closed first; with one still
/// open it fails and keeps the handles. Nothing where no pool is installed.
pub fn release() -> Result<(), InstallError> {
    let installed = INSTALLED.with(|installed| installed.borrow().clone());
    match installed {
        Some(pool) => pool.pause().map_err(InstallError::Opfs),
        None => Ok(()),
    }
}

thread_local! {
    /// The pool [`pool`] installed in this worker.
    static INSTALLED: std::cell::RefCell<Option<OpfsSAHPoolUtil>> =
        const { std::cell::RefCell::new(None) };
}

/// The worker's pool, installed or reused, with its handles taken again
/// after [`release`]; `None` where OPFS is missing.
async fn pool() -> Result<Option<OpfsSAHPoolUtil>, InstallError> {
    if !js_sys::global().is_instance_of::<DedicatedWorkerGlobalScope>() {
        return Err(InstallError::NotInWorker);
    }
    match sahpool::install::<WasmOsCallback>(&OpfsSAHPoolCfg::default(), true).await {
        Ok(pool) => {
            if pool.is_paused() {
                pool.resume().await.map_err(InstallError::Opfs)?;
            }
            INSTALLED.with(|installed| *installed.borrow_mut() = Some(pool.clone()));
            Ok(Some(pool))
        }
        Err(error) if opfs_is_missing(&error) => Ok(None),
        Err(error) => Err(InstallError::Opfs(error)),
    }
}

/// Whether a database file exists at `path` on OPFS, in the pool
/// [`install`] makes the default VFS, which it installs or reuses; `false`
/// where OPFS is missing, since a copy in memory is gone with its worker.
/// It fails as `install` does: outside a dedicated Web Worker, or when the
/// pool cannot be opened.
pub async fn exists(path: &str) -> Result<bool, InstallError> {
    match pool().await? {
        Some(pool) => pool.contains(path).map_err(InstallError::Opfs),
        None => Ok(false),
    }
}

/// Removes the file at `path` from the pool [`install`] makes the default
/// VFS, which it installs or reuses (NOC-531); whether there was one. It
/// is never open: a database is deleted only when it is closed. Nothing
/// where OPFS is missing. It fails as `install` does.
pub async fn remove(path: &str) -> Result<bool, InstallError> {
    match pool().await? {
        Some(pool) => pool.remove(path).map_err(InstallError::Opfs),
        None => Ok(false),
    }
}

/// Makes room in the pool for `slots` more files beyond those it holds, as
/// a database with its journal needs two (RFC 0006, "Where a database
/// lives"; NOC-231): the pool grows when it has fewer. Nothing where OPFS
/// is missing. It fails as `install` does.
pub async fn reserve(slots: usize) -> Result<(), InstallError> {
    match pool().await? {
        Some(pool) => {
            let files = pool.len().map_err(InstallError::Opfs)?;
            pool.ensure_capacity(files + slots)
                .await
                .map_err(InstallError::Opfs)
        }
        None => Ok(()),
    }
}

/// Whether `error` says the browser has no OPFS here: the API is missing,
/// or the browser refuses the OPFS root, as Firefox and WebKit do in a
/// private window (NOC-33's findings, "Private window").
fn opfs_is_missing(error: &OpfsSAHError) -> bool {
    match error {
        OpfsSAHError::NotSupported => true,
        OpfsSAHError::Opfs { operation, .. } => *operation == "get OPFS root",
        _ => false,
    }
}
