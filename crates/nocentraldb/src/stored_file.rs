//! Stored files (RFC 0022, "On a member", "What a member sees before the
//! bytes arrive", "What changes for developers"; NOC-853): a file up to
//! 1 GiB that the member keeps sealed in its store beside the database,
//! natively in `<database file>-files`, and that a field refers to by a
//! reference in the log. [`SpaceFiles::add`] seals one into the store and
//! returns a [`File`] to set in a write; a read gives it back as a [`File`],
//! whose key the SDK keeps to itself; [`SpaceFiles::open`] answers its
//! [`FileState`] at once, [`SpaceFiles::reader`] opens its bytes, and
//! [`SpaceFiles::info`] and [`DbFiles::local_size`] serve the app's cache.

#[cfg(not(target_arch = "wasm32"))]
mod store_lock;

use std::fmt;
use std::io::{self, Cursor, Read};

use data_encoding::HEXLOWER;
use ncdb_core::file_reference::{DEFAULT_MEDIA_TYPE, FileReference};
use ncdb_core::file_store::{FileStore, Local, MemoryStorage, Storage, StoreError};
use ncdb_core::sealed_file::FileId;
use zeroize::Zeroizing;

use crate::date::Timestamp;
use crate::db::{Db, Inner, lock};
use crate::error::{Error, ErrorCode};
use crate::space::Space;

/// The largest stored file, 1 GiB (RFC 0022, "At the relay").
const LARGEST: u64 = 1 << 30;

/// How much of the app's reader [`SpaceFiles::add`] seals at a time.
const READ: usize = 64 * 1024;

/// A stored file, as a read gives it and a write sets it: its id, its
/// name if it has one, its media type and its size. Made by
/// [`SpaceFiles::add`] or read with `get::<File>`, never built by the app.
/// It carries the file's key for the SDK, which no getter gives, and its
/// `Debug` output names only the id and the size.
#[derive(Clone)]
#[non_exhaustive]
pub struct File {
    id: String,
    name: Option<String>,
    media_type: String,
    size: u64,
    file_id: FileId,
    /// The reference's canonical CBOR, which holds the file key.
    reference: Zeroizing<Vec<u8>>,
    /// The store that holds the file: the space and the database `add`
    /// sealed it into, or that a read gave it from.
    holder: Holder,
}

impl PartialEq for File {
    fn eq(&self, other: &File) -> bool {
        *self.reference == *other.reference
    }
}

impl Eq for File {}

impl fmt::Debug for File {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("File")
            .field("id", &self.id)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl File {
    /// The file id, as 64 lowercase hex digits.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The file's name as the app gave it, such as `"receipt.pdf"`.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The file's media type, `"application/octet-stream"` when the app
    /// gave none.
    pub fn media_type(&self) -> &str {
        &self.media_type
    }

    /// The file's length in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The file a reference names. An empty name is no name: the
    /// reference carries no key 5.
    pub(crate) fn from_reference(mut reference: FileReference, holder: Holder) -> File {
        reference.name = reference.name.filter(|name| !name.is_empty());
        File {
            id: HEXLOWER.encode(&reference.id.0),
            name: reference.name.clone(),
            media_type: reference.media_type.clone(),
            size: reference.size,
            file_id: reference.id,
            reference: Zeroizing::new(reference.encode()),
            holder,
        }
    }

    /// The store that holds the file.
    pub(crate) fn holder(&self) -> Holder {
        self.holder
    }

    /// The file id.
    pub(crate) fn file_id(&self) -> FileId {
        self.file_id
    }

    /// The file's reference, as a set carries it (RFC 0022, "How a field
    /// refers to a stored file").
    pub(crate) fn reference(&self) -> FileReference {
        let mut value = ncdb_core::cbor::decode(&self.reference)
            .expect("a file holds the canonical CBOR of its reference");
        let reference = FileReference::from_value(&value).expect("a file holds a reference");
        // The decoded map's copy of the key goes, as the key's own does.
        if let ncdb_core::cbor::Value::Map(map) = &mut value {
            for entry in map.values_mut() {
                if let ncdb_core::cbor::Value::Bytes(bytes) = entry {
                    zeroize::Zeroize::zeroize(bytes);
                }
            }
        }
        reference
    }
}

/// The store of one space in one member's database: a stored file lies in
/// the store of the space and the database that added or read it, and a
/// write elsewhere would name a file that store does not hold (pm,
/// 2026-12-20, NOC-853).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Holder {
    pub(crate) space: ncdb_core::ids::SpaceId,
    /// The member id of the database.
    pub(crate) member: [u8; 32],
}

impl Holder {
    /// The store of `space` in the database `inner`.
    pub(crate) fn of(inner: &Inner, space: ncdb_core::ids::SpaceId) -> Holder {
        Holder {
            space,
            member: inner.member.key().id().0,
        }
    }
}

/// What [`SpaceFiles::add`] needs besides the bytes: the file's size, which
/// sealing needs before the first byte, its name and its media type.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileMeta {
    size: u64,
    name: Option<String>,
    media_type: Option<String>,
}

impl fmt::Debug for FileMeta {
    /// Names only the size.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileMeta")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl FileMeta {
    /// A file of `size` bytes, with no name and no media type.
    pub fn new(size: u64) -> FileMeta {
        FileMeta {
            size,
            name: None,
            media_type: None,
        }
    }

    /// The same, named `name`.
    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> FileMeta {
        self.name = Some(name.into());
        self
    }

    /// The same, of the media type `media_type`, such as `"image/jpeg"`.
    #[must_use]
    pub fn media_type(mut self, media_type: impl Into<String>) -> FileMeta {
        self.media_type = Some(media_type.into());
        self
    }
}

/// What this member holds of a stored file (RFC 0022, "What a member sees
/// before the bytes arrive"): local information, never part of the shared
/// state, read at once and without the network.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileState {
    /// The file is local: [`SpaceFiles::reader`] opens it.
    Here,
    /// The member does not hold the file.
    Remote,
    /// The member is loading the file, with the bytes so far.
    Fetching {
        /// The file's bytes received so far.
        received: u64,
        /// The file's length in bytes.
        size: u64,
    },
    /// The relay does not hold the file yet.
    Waiting,
    /// The file's bytes do not open with its reference.
    Damaged {
        /// The member whose change carried the reference.
        author: crate::members::MemberId,
    },
}

/// What [`SpaceFiles::info`] gives the app's cache: the file's size,
/// whether it is local, and when this device last opened it. When it was
/// last opened is local information: it never leaves the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileInfo {
    /// The file's length in bytes.
    pub size: u64,
    /// Whether this device holds the file whole.
    pub local: bool,
    /// When this device last opened the file, if it did since it holds it.
    pub last_opened: Option<Timestamp>,
}

/// The bytes of a local stored file, from [`SpaceFiles::reader`], checked
/// whole before the first byte is read.
#[derive(Debug)]
pub struct FileReader(Cursor<Zeroizing<Vec<u8>>>);

impl Read for FileReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

/// The storage of the member's stored files: a directory natively, memory
/// for a database in memory.
pub(crate) struct AnyStorage(Box<dyn Storage + Send>);

impl AnyStorage {
    pub(crate) fn memory() -> AnyStorage {
        AnyStorage(Box::new(MemoryStorage::default()))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn directory(database: &std::path::Path) -> AnyStorage {
        let root = ncdb_core::file_store::layout::directory(database);
        AnyStorage(Box::new(ncdb_core::file_store::DirectoryStorage::new(root)))
    }
}

impl Storage for AnyStorage {
    fn size(&self, name: &str) -> io::Result<Option<u64>> {
        self.0.size(name)
    }
    fn read(&self, name: &str, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(name, offset, buf)
    }
    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.0.append(name, bytes)
    }
    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        self.0.truncate(name, len)
    }
    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        self.0.rename(from, to)
    }
    fn remove(&mut self, name: &str) -> io::Result<()> {
        self.0.remove(name)
    }
    fn list(&self) -> io::Result<Vec<String>> {
        self.0.list()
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
/// natively, in memory for a database in memory, and none in a browser,
/// until its store is built (NOC-853, B1). The first handle of a database
/// in this process, when no other process holds it open, removes what a
/// crash left: files being added, and files no write set; any other handle
/// joins the store and cleans nothing.
pub(crate) fn open_store(
    database: Option<&std::path::Path>,
    held: Option<&crate::delete::Held>,
    view: &mut ncdb_core::view::View,
) -> Result<(Option<Store>, Added), Error> {
    let failed = |error: StoreError| Error::new(ErrorCode::StorageFailed, error.to_string());
    let Some(database) = database else {
        let store = FileStore::new(AnyStorage::memory(), view).map_err(failed)?;
        return Ok((Some(store), Added::default()));
    };
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (database, held);
        Ok((None, Added::default()))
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
                        _lock: store_lock,
                    },
                );
                store
            }
        };
        let added = Added {
            files: Default::default(),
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
            files, view, added, ..
        } = self;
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
        for (space, id) in gone {
            if view.stored_file_unset(space, id).unwrap_or(false) {
                let _ = files.remove(view, space, id);
            }
        }
    }
}

/// `InvalidValue` for a file another space's store, or another member's
/// database, holds, as a write refuses it.
fn held_here(inner: &Inner, space: ncdb_core::ids::SpaceId, file: &File) -> Result<(), Error> {
    match file.holder == Holder::of(inner, space) {
        true => Ok(()),
        false => Err(Error::new(
            ErrorCode::InvalidValue,
            crate::texts::error::STORED_FILE_OF_ANOTHER_SPACE,
        )),
    }
}

/// The stored files of `space` that a write set and the relay has not
/// committed: the ones a push uploads first (RFC 0022, "Writing").
pub(crate) fn waiting(inner: &Inner, space: ncdb_core::ids::SpaceId) -> Vec<FileId> {
    let (Ok(files), Ok(unset)) = (
        inner.view.uncommitted_stored_files(),
        inner.view.unset_stored_files(),
    ) else {
        return Vec::new();
    };
    files
        .into_iter()
        .filter(|file| file.0 == space && !unset.contains(file))
        .map(|(_, id)| id)
        .collect()
}

/// The error a store's failure gives the app.
fn store_error(error: StoreError) -> Error {
    let code = match &error {
        StoreError::TooLarge => ErrorCode::FileTooLarge,
        StoreError::Length => ErrorCode::InvalidValue,
        StoreError::NotLocal => ErrorCode::FileNotLocal,
        StoreError::Damaged(_) => ErrorCode::FileDamaged,
        _ => ErrorCode::StorageFailed,
    };
    Error::new(code, error.to_string())
}

/// The member's store, or `StorageUnavailable` where it has none yet.
fn store(inner: &mut Inner) -> Result<(&mut Store, &mut ncdb_core::view::View), Error> {
    let Inner { files, view, .. } = inner;
    match files {
        Some(files) => Ok((files, view)),
        None => Err(Error::new(
            ErrorCode::StorageUnavailable,
            crate::texts::error::STORED_FILES_UNAVAILABLE,
        )),
    }
}

/// The stored files of one space, from [`Space::files`].
#[derive(Debug)]
pub struct SpaceFiles<'a> {
    pub(crate) space: &'a Space,
}

impl Space {
    /// The stored files of this space (RFC 0022, "On a member").
    pub fn files(&self) -> SpaceFiles<'_> {
        SpaceFiles { space: self }
    }
}

impl SpaceFiles<'_> {
    /// Seals the file `reader` gives into the member's store and returns it
    /// to set in a write; it is local on this device at once and needs no
    /// relay. The file must be `meta.size` bytes long: more or fewer is
    /// `InvalidValue`, and nothing is kept. A file above 1 GiB is
    /// `FileTooLarge` before a byte is read. A file that no write sets
    /// is deleted when the database closes.
    pub async fn add(&self, mut reader: impl Read, meta: FileMeta) -> Result<File, Error> {
        if meta.size > LARGEST {
            return Err(Error::new(
                ErrorCode::FileTooLarge,
                crate::texts::error::stored_file_too_large(LARGEST, meta.size),
            ));
        }
        let space = self.space.id().0;
        let mut add = {
            let mut inner = lock(self.space.inner());
            let (store, _) = store(&mut inner)?;
            store.add(space, meta.size).map_err(store_error)?
        };
        let mut buf = vec![0; READ];
        loop {
            let read = match reader.read(&mut buf) {
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    let mut inner = lock(self.space.inner());
                    if let Ok((store, _)) = store(&mut inner) {
                        // A file abort leaves behind goes on the next first
                        // open.
                        let _ = add.abort(store);
                    }
                    return Err(Error::new(
                        ErrorCode::InvalidValue,
                        crate::texts::error::stored_file_unreadable(error),
                    ));
                }
            };
            if read == 0 {
                break;
            }
            let mut inner = lock(self.space.inner());
            let (store, _) = store(&mut inner)?;
            if let Err(error) = add.push(store, &buf[..read]) {
                let _ = add.abort(store);
                return Err(store_error(error));
            }
        }
        let mut inner = lock(self.space.inner());
        let (store, view) = store(&mut inner)?;
        let (id, key) = add.finish(store, view).map_err(store_error)?;
        inner.added.insert(space, id);
        let media_type = meta
            .media_type
            .unwrap_or_else(|| DEFAULT_MEDIA_TYPE.to_owned());
        Ok(File::from_reference(
            FileReference {
                id,
                key,
                size: meta.size,
                media_type,
                name: meta.name,
            },
            Holder::of(&inner, space),
        ))
    }

    /// The file's state on this member, at once and without the network.
    pub async fn open(&self, file: &File) -> Result<FileState, Error> {
        let mut inner = lock(self.space.inner());
        held_here(&inner, self.space.id().0, file)?;
        let (store, _) = store(&mut inner)?;
        let local = store
            .local(self.space.id().0, file.file_id)
            .map_err(store_error)?;
        Ok(match local {
            Local::Here => FileState::Here,
            Local::Partial(_) | Local::Absent => FileState::Remote,
        })
    }

    /// The bytes of a local file, checked whole against its reference, and
    /// noted as opened now. A file this device does not hold whole is
    /// `FileNotLocal`; one whose bytes do not open with its reference is
    /// `FileDamaged`.
    pub async fn reader(&self, file: &File) -> Result<FileReader, Error> {
        let mut inner = lock(self.space.inner());
        held_here(&inner, self.space.id().0, file)?;
        let (store, view) = store(&mut inner)?;
        let space = self.space.id().0;
        if store.local(space, file.file_id).map_err(store_error)? != Local::Here {
            return Err(store_error(StoreError::NotLocal));
        }
        let reference = file.reference();
        let mut bytes = Zeroizing::new(Vec::with_capacity(
            usize::try_from(reference.size).unwrap_or(0),
        ));
        store
            .open(
                view,
                space,
                &reference,
                crate::clock::now_millis(),
                |chunk| bytes.extend_from_slice(chunk),
            )
            .map_err(store_error)?;
        Ok(FileReader(Cursor::new(bytes)))
    }

    /// The file's size, whether this device holds it whole, and when this
    /// device last opened it.
    pub async fn info(&self, file: &File) -> Result<FileInfo, Error> {
        let mut inner = lock(self.space.inner());
        held_here(&inner, self.space.id().0, file)?;
        store(&mut inner)?;
        let record = inner
            .view
            .stored_file(self.space.id().0, file.file_id)
            .map_err(crate::error::storage)?;
        Ok(FileInfo {
            size: file.size,
            local: record.is_some(),
            last_opened: record
                .and_then(|record| record.last_opened)
                .and_then(|at| Timestamp::from_millis(i64::try_from(at).ok()?).ok()),
        })
    }
}

/// The stored files of every space of the database, from [`Db::files`].
#[derive(Debug)]
pub struct DbFiles<'a> {
    pub(crate) db: &'a Db,
}

impl Db {
    /// The stored files of every space of this database (RFC 0022, "What
    /// the app's cache needs").
    pub fn files(&self) -> DbFiles<'_> {
        DbFiles { db: self }
    }
}

impl DbFiles<'_> {
    /// The sealed bytes of every stored file this device holds whole.
    pub async fn local_size(&self) -> Result<u64, Error> {
        let mut inner = self.db.lock();
        store(&mut inner)?;
        inner
            .view
            .stored_files_size()
            .map_err(crate::error::storage)
    }
}

#[cfg(test)]
mod tests {
    use ncdb_core::file_reference::FileReference;
    use ncdb_core::keys::FileKey;
    use ncdb_core::sealed_file::FileId;

    use super::File;

    #[test]
    fn a_reference_with_an_empty_name_reads_as_a_file_without_a_name() {
        let reference = |name: Option<&str>| FileReference {
            id: FileId([7; 32]),
            key: FileKey::from_bytes([9; 32]),
            size: 3,
            media_type: "text/plain".into(),
            name: name.map(str::to_owned),
        };
        let empty = File::from_reference(
            reference(Some("")),
            super::Holder {
                space: ncdb_core::ids::SpaceId([1; 16]),
                member: [2; 32],
            },
        );
        let none = File::from_reference(
            reference(None),
            super::Holder {
                space: ncdb_core::ids::SpaceId([1; 16]),
                member: [2; 32],
            },
        );
        assert_eq!(empty.name, None);
        assert_eq!(empty, none, "both carry no key 5");
        assert_eq!(empty.reference().encode(), reference(None).encode());
    }
}
