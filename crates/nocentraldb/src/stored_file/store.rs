//! The member's store of stored files as the database holds it (RFC 0022,
//! "On a member"; NOC-853): the storage, natively a directory and memory
//! for a database in memory; the registration its handles share in this
//! process; the store's lock; and what the last handle cleans up.

use super::*;

/// The storage of the member's stored files: a directory natively, OPFS
/// in a browser, memory for a database in memory.
pub(crate) struct AnyStorage {
    storage: Box<Dyn>,
    /// The browser's store on OPFS, whose calls are prepared and settled.
    #[cfg(target_arch = "wasm32")]
    opfs: Option<super::opfs::Opfs>,
}

/// A storage the database can move between threads; a browser's keeps
/// its JavaScript objects in its worker's registry.
type Dyn = dyn Storage + Send;

impl AnyStorage {
    pub(crate) fn memory() -> AnyStorage {
        AnyStorage {
            storage: Box::new(MemoryStorage::default()),
            #[cfg(target_arch = "wasm32")]
            opfs: None,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn directory(database: &std::path::Path) -> AnyStorage {
        let root = ncdb_core::file_store::layout::directory(database);
        AnyStorage {
            storage: Box::new(ncdb_core::file_store::DirectoryStorage::new(root)),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn opfs(opfs: super::opfs::Opfs) -> AnyStorage {
        AnyStorage {
            storage: Box::new(opfs.storage()),
            opfs: Some(opfs),
        }
    }

    /// The browser's store on OPFS, when this is it.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn on_opfs(&self) -> Option<&super::opfs::Opfs> {
        self.opfs.as_ref()
    }
}

impl Storage for AnyStorage {
    fn size(&self, name: &str) -> io::Result<Option<u64>> {
        self.storage.size(name)
    }
    fn read(&self, name: &str, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.storage.read(name, offset, buf)
    }
    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.storage.append(name, bytes)
    }
    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        self.storage.truncate(name, len)
    }
    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        self.storage.rename(from, to)
    }
    fn remove(&mut self, name: &str) -> io::Result<()> {
        self.storage.remove(name)
    }
    fn list(&self) -> io::Result<Vec<String>> {
        self.storage.list()
    }
}

/// The member's store of stored files.
pub(crate) type Store = FileStore<AnyStorage>;

/// Where the stored files `space.files().add` sealed on one handle are
/// kept until the database closes: with the database's registration in
/// this process, so that the last handle to close deletes those that no
/// write of any handle set (RFC 0022, "Writing"; pm, 2026-12-20, NOC-853),
/// or, for a database in memory, with the handle itself.
#[derive(Default)]
pub(crate) struct Added {
    files: std::collections::BTreeSet<(ncdb_core::ids::SpaceId, FileId)>,
    /// The files whose bytes did not open, with the member who wrote each
    /// into its space, for a database in memory; a database on disk keeps
    /// them with its registration, for every handle of this process.
    damaged:
        std::collections::BTreeMap<(ncdb_core::ids::SpaceId, FileId), ncdb_core::ids::MemberId>,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    at: Option<std::path::PathBuf>,
}

impl Added {
    /// Notes that this handle added the file `id` of `space`.
    pub(crate) fn insert(&mut self, space: ncdb_core::ids::SpaceId, id: FileId) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(at) = &self.at {
            let mut open = OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(registered) = open.get_mut(at) {
                registered.added.insert((space, id));
                return;
            }
        }
        self.files.insert((space, id));
    }

    /// The database file whose store this is, for a database on disk.
    pub(crate) fn database(&self) -> Option<std::path::PathBuf> {
        self.at.clone()
    }

    /// The member who wrote the file `key` into its space, when its bytes
    /// did not open in this process.
    pub(crate) fn damaged_author(
        &self,
        key: (ncdb_core::ids::SpaceId, FileId),
    ) -> Option<ncdb_core::ids::MemberId> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(at) = &self.at {
            let open = OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(registered) = open.get(at) {
                return registered.damaged.get(&key).copied();
            }
        }
        self.damaged.get(&key).copied()
    }

    /// Runs `f` on the files of this process that did not open: those of
    /// the registration, or this handle's for a database in memory.
    pub(crate) fn damaged<R>(
        &mut self,
        f: impl FnOnce(
            &mut std::collections::BTreeMap<
                (ncdb_core::ids::SpaceId, FileId),
                ncdb_core::ids::MemberId,
            >,
        ) -> R,
    ) -> R {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(at) = &self.at {
            let mut open = OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(registered) = open.get_mut(at) {
                return f(&mut registered.damaged);
            }
        }
        f(&mut self.damaged)
    }
}

/// One database's store as this process holds it.
#[cfg(not(target_arch = "wasm32"))]
struct Registered {
    /// The downloads its handles share.
    downloads: ncdb_core::file_store::Downloads,
    /// How many handles hold it.
    handles: usize,
    /// The files its handles added.
    added: std::collections::BTreeSet<(ncdb_core::ids::SpaceId, FileId)>,
    /// The files whose bytes did not open, for every handle, until the
    /// next `keep`; a new process forgets them.
    damaged:
        std::collections::BTreeMap<(ncdb_core::ids::SpaceId, FileId), ncdb_core::ids::MemberId>,
    /// The store's lock, held shared to tell another process the database
    /// is open here; released when the last handle closes.
    _lock: store_lock::StoreLock,
}

/// The stores open in this process, by the database file under its
/// canonical directory.
#[cfg(not(target_arch = "wasm32"))]
static OPEN: std::sync::Mutex<std::collections::BTreeMap<std::path::PathBuf, Registered>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// The store of the database at `database`: in `<database file>-files`
/// natively, in memory for a database in memory, and on OPFS in a browser,
/// tidied after its first file call there. The first handle of a database
/// in this process, when no other process holds it open, removes what a
/// crash left: files being added, and files no write set; any other handle
/// joins the store and cleans nothing.
pub(crate) fn open_store(
    database: Option<&std::path::Path>,
    held: Option<&crate::delete::Held>,
    view: &mut ncdb_core::view::View,
) -> Result<(Option<Store>, Added), Error> {
    let failed = super::store_error;
    let Some(database) = database else {
        let store = FileStore::new(AnyStorage::memory(), view).map_err(failed)?;
        return Ok((Some(store), Added::default()));
    };
    // A browser's store on OPFS, in the folder of the database's name: its
    // path is `/<name>/nocentraldb.sqlite`. Opening it touches nothing on
    // OPFS; the first file call finds the folder, and tidies it after it
    // answers.
    #[cfg(target_arch = "wasm32")]
    {
        let _ = held;
        let name = database
            .parent()
            .and_then(|folder| folder.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let store = FileStore::untidied(AnyStorage::opfs(super::opfs::Opfs::new(name)));
        Ok((Some(store), Added::default()))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        // The store registers under the directory as `delete::hold` holds
        // it, canonical, whatever the app's spelling of the path.
        let canonical = held.map(|held| held.path().join(crate::db::DATABASE_FILE));
        let database = canonical.as_deref().unwrap_or(database);
        let mut open = OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let storage = AnyStorage::directory(database);
        let store = match open.get_mut(database) {
            Some(registered) => {
                registered.handles += 1;
                FileStore::join(storage, registered.downloads.clone())
            }
            None => {
                let locking = |error: std::io::Error| {
                    crate::keys::io(crate::texts::part::STORED_FILES_UNLOCKABLE, &error)
                };
                let mut store_lock = store_lock::StoreLock::take(database).map_err(locking)?;
                let store = match store_lock.alone() {
                    true => {
                        let mut store = FileStore::new(storage, view).map_err(failed)?;
                        for (space, id) in
                            view.unset_stored_files().map_err(crate::error::storage)?
                        {
                            store.remove(view, space, id).map_err(failed)?;
                        }
                        // The lock files downloads left: none runs now.
                        store_lock::PartLock::clear_all(database)
                            .map_err(|error| failed(StoreError::Io(error)))?;
                        store
                    }
                    false => FileStore::join(storage, Default::default()),
                };
                store_lock.share().map_err(locking)?;
                open.insert(
                    database.to_owned(),
                    Registered {
                        downloads: store.downloads(),
                        handles: 1,
                        added: Default::default(),
                        damaged: Default::default(),
                        _lock: store_lock,
                    },
                );
                store
            }
        };
        let added = Added {
            files: Default::default(),
            damaged: Default::default(),
            at: Some(database.to_owned()),
        };
        Ok((Some(store), added))
    }
}

impl Drop for Inner {
    /// Leaves the store's registration; the last handle of a database, or
    /// a database in memory, deletes the stored files added on it that no
    /// write set.
    fn drop(&mut self) {
        let Inner {
            files, view, loads, ..
        } = self;
        let added = &mut loads.added;
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut gone = std::mem::take(&mut added.files);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(at) = added.at.take() {
            let mut open = OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(registered) = open.get_mut(&at) {
                registered.handles -= 1;
                if registered.handles == 0 {
                    gone.extend(std::mem::take(&mut registered.added));
                    open.remove(&at);
                }
            }
        }
        let Some(files) = files else { return };
        // A browser gives its database up when another tab takes it over,
        // and the page may still set the file there: its tidying deletes
        // an unset file 24 hours after it was added instead (NOC-1075).
        #[cfg(target_arch = "wasm32")]
        if let Some(opfs) = files.storage().on_opfs() {
            opfs.close();
            return;
        }
        for (space, id) in gone {
            if view.stored_file_unset(space, id).unwrap_or(false) {
                let _ = files.remove(view, space, id);
            }
        }
    }
}

/// Closes every OPFS handle of the browser database `inner`'s store of
/// stored files at once, when its tab gives the database up: its calls
/// still running fail at their next step, and the tab that takes the
/// database over opens the files without waiting for them to wind down.
#[cfg(target_arch = "wasm32")]
pub(crate) fn give_up(inner: &std::sync::Arc<std::sync::Mutex<crate::db::Inner>>) {
    let opfs = crate::db::lock(inner)
        .files
        .as_ref()
        .and_then(|store| store.storage().on_opfs().cloned());
    if let Some(opfs) = opfs {
        opfs.close();
    }
}
