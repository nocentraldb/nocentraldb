//! Stored files (RFC 0022, "On a member", "What a member sees before the
//! bytes arrive", "What changes for developers"; NOC-853): a file up to
//! 1 GiB that the member keeps sealed in its store beside the database,
//! natively in `<database file>-files`, and that a field refers to by a
//! reference in the log. [`SpaceFiles::add`] seals one into the store and
//! returns a [`File`] to set in a write; a read gives it back as a [`File`],
//! whose key the SDK keeps to itself; [`SpaceFiles::open`] answers its
//! [`FileState`] at once, [`SpaceFiles::reader`] opens its bytes, and
//! [`SpaceFiles::info`] and [`DbFiles::local_size`] serve the app's cache.

/// Adds above a browser's cache limit, which only the bridge makes.
#[cfg(any(test, feature = "bridge"))]
pub(crate) mod large;
#[cfg(target_arch = "wasm32")]
pub(crate) mod opfs;
mod prepared;
mod reader;
mod store;
#[cfg(not(target_arch = "wasm32"))]
mod store_lock;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "stored_file/unset_reference_tests.rs"]
mod unset_reference_tests;

pub(crate) use prepared::{Prepared, names_of, prepare};
pub use reader::FileReader;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use store::AnyStorage;
#[cfg(target_arch = "wasm32")]
pub(crate) use store::give_up;
pub(crate) use store::{Added, Store, open_store};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use store_lock::PartLock;
/// No download lock in a browser, whose store comes with B1.
#[cfg(target_arch = "wasm32")]
pub(crate) struct PartLock;

#[cfg(target_arch = "wasm32")]
impl PartLock {
    pub(crate) fn remove(self) -> io::Result<()> {
        Ok(())
    }
}

use std::fmt;
use std::io::{self, Read};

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
pub(crate) const LARGEST: u64 = 1 << 30;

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

    /// The file as the store `holder` holds it: after a move copied it
    /// there (NOC-954).
    pub(crate) fn held_by(mut self, holder: Holder) -> File {
        self.holder = holder;
        self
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
    pub(crate) size: u64,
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
        /// The member who wrote the file into the space: of the
        /// references to it, live ones first, the one that arrived first
        /// on this device.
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
pub(crate) fn waiting(
    inner: &Inner,
    space: ncdb_core::ids::SpaceId,
) -> Result<Vec<FileId>, ncdb_core::view::Error> {
    inner.view.stored_files_to_upload(space)
}

/// `InvalidValue` for a file another space's store holds, and
/// `StorageUnavailable` where the member has no store yet.
pub(crate) fn held_here_with_store(
    inner: &mut Inner,
    space: ncdb_core::ids::SpaceId,
    file: &File,
) -> Result<(), Error> {
    held_here(inner, space, file)?;
    store(inner).map(|_| ())
}

/// Deletes the local copy of the file `id` of `space`.
pub(crate) fn remove(
    inner: &mut Inner,
    space: ncdb_core::ids::SpaceId,
    id: FileId,
) -> Result<(), Error> {
    #[cfg(not(target_arch = "wasm32"))]
    let database = inner.loads.added.database();
    let (store, view) = store(inner)?;
    store.remove(view, space, id).map_err(store_error)?;
    // A lock file a download left goes too, unless a download holds it.
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(database) = database {
        PartLock::clear(&database, space, id)
            .map_err(|error| store_error(StoreError::Io(error)))?;
    }
    Ok(())
}

/// `storageFull` for a write the disk or the quota had no room for,
/// `storageFailed` for any other failure of the file system.
pub(crate) fn io_code(error: &io::Error) -> ErrorCode {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => ErrorCode::StorageFull,
        _ => ErrorCode::StorageFailed,
    }
}

/// The error a store's failure gives the app: `storageFull` when the disk
/// or the quota is full, as for the database (RFC 0009).
pub(crate) fn store_error(error: StoreError) -> Error {
    let code = match &error {
        StoreError::TooLarge => ErrorCode::FileTooLarge,
        StoreError::Length => ErrorCode::InvalidValue,
        StoreError::NotLocal => ErrorCode::FileNotLocal,
        StoreError::Damaged(_) => ErrorCode::FileDamaged,
        StoreError::Io(error) => io_code(error),
        StoreError::View(error) if error.is_full() => ErrorCode::StorageFull,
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
        let mut prepared = prepare(self.space.inner(), Vec::new()).await?;
        let mut add = {
            let mut inner = lock(self.space.inner());
            let (store, _) = store(&mut inner)?;
            store.add(space, meta.size).map_err(store_error)?
        };
        // The file being added, made at once so that its bytes go through
        // its handle in a browser.
        let adding = add.name().to_owned();
        prepared.also(vec![adding.clone()]).await?;
        if let Err(error) = prepared.create(&adding).await {
            let mut inner = lock(self.space.inner());
            if let Ok((store, _)) = store(&mut inner) {
                let _ = add.abort(store);
            }
            return Err(error);
        }
        let mut buf = vec![0; READ];
        loop {
            let read = match reader.read(&mut buf) {
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    {
                        let mut inner = lock(self.space.inner());
                        if let Ok((store, _)) = store(&mut inner) {
                            // A file abort leaves behind goes on the next
                            // tidying.
                            let _ = add.abort(store);
                        }
                    }
                    let _ = prepared.settle().await;
                    return Err(Error::new(
                        ErrorCode::InvalidValue,
                        crate::texts::error::stored_file_unreadable(error),
                    ));
                }
            };
            if read == 0 {
                break;
            }
            let pushed = {
                let mut inner = lock(self.space.inner());
                let (store, _) = store(&mut inner)?;
                add.push(store, &buf[..read])
            };
            if let Err(error) = pushed {
                {
                    let mut inner = lock(self.space.inner());
                    if let Ok((store, _)) = store(&mut inner) {
                        let _ = add.abort(store);
                    }
                }
                let _ = prepared.settle().await;
                return Err(store_error(error));
            }
        }
        // In the same locked step as the finish that writes the file's row:
        // the row keeps the file's reference and when it was added, so that
        // another session of the database finds it and a browser's tidying
        // knows its age (NOC-1075), and the file is held from the tidying
        // until its rename is done.
        let media_type = meta
            .media_type
            .unwrap_or_else(|| DEFAULT_MEDIA_TYPE.to_owned());
        let name = meta.name;
        let (finished, held) = {
            let mut inner = lock(self.space.inner());
            let holder = Holder::of(&inner, space);
            let Inner { files, view, .. } = &mut *inner;
            let store = files.as_mut().ok_or_else(|| {
                Error::new(
                    ErrorCode::StorageUnavailable,
                    crate::texts::error::STORED_FILES_UNAVAILABLE,
                )
            })?;
            let finished = add
                .finish(store, view)
                .map_err(store_error)
                .and_then(|(id, key)| {
                    let file = File::from_reference(
                        FileReference {
                            id,
                            key,
                            size: meta.size,
                            media_type,
                            name,
                        },
                        holder,
                    );
                    view.note_stored_file_reference(
                        space,
                        id,
                        &file.reference().encode(),
                        crate::clock::now_millis(),
                    )
                    .map_err(crate::error::storage)?;
                    Ok(file)
                });
            let held = finished
                .as_ref()
                .ok()
                .map(|file| store.hold(space, file.file_id));
            (finished, held)
        };
        // The rename to the file's name happens before the add answers.
        prepared.settle().await?;
        drop(held);
        let file = finished?;
        lock(self.space.inner())
            .loads
            .added
            .insert(space, file.file_id);
        Ok(file)
    }

    /// The file's state on this member, at once and without the network.
    pub async fn open(&self, file: &File) -> Result<FileState, Error> {
        let space = self.space.id().0;
        let _prepared = prepare(self.space.inner(), names_of(space, file.file_id)).await?;
        let mut inner = lock(self.space.inner());
        held_here_with_store(&mut inner, space, file)?;
        Ok(crate::file_loads::state(&inner, space, file))
    }

    /// The bytes of a local file, checked whole against its reference, and
    /// noted as opened now. A file this device does not hold whole is
    /// `FileNotLocal`; one whose bytes do not open with its reference is
    /// `FileDamaged`.
    pub async fn reader(&self, file: &File) -> Result<FileReader, Error> {
        let space = self.space.id().0;
        // The reader holds its file's handle for as long as it reads.
        let prepared = prepare(self.space.inner(), names_of(space, file.file_id)).await?;
        let sealed = {
            let mut inner = lock(self.space.inner());
            held_here(&inner, space, file)?;
            let (store, view) = store(&mut inner)?;
            if store.local(space, file.file_id).map_err(store_error)? != Local::Here {
                return Err(store_error(StoreError::NotLocal));
            }
            let sealed = view
                .stored_file(space, file.file_id)
                .map_err(crate::error::storage)?
                .ok_or_else(|| store_error(StoreError::NotLocal))?
                .sealed_size;
            view.note_stored_file_opened(space, file.file_id, crate::clock::now_millis())
                .map_err(crate::error::storage)?;
            sealed
        };
        FileReader::new(self.space.inner().clone(), space, file, sealed, prepared)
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
    use crate::error::ErrorCode;
    use ncdb_core::file_store::StoreError;

    /// Only a full disk or quota tells the app to free space (RFC 0009,
    /// `storageFull`): a full store gives it as the database does.
    #[test]
    fn a_full_disk_or_quota_in_the_store_is_storage_full() {
        use std::io::{Error, ErrorKind};
        for kind in [ErrorKind::StorageFull, ErrorKind::QuotaExceeded] {
            let error = super::store_error(StoreError::Io(Error::from(kind)));
            assert_eq!(error.code(), ErrorCode::StorageFull, "{kind:?}");
        }
        let broken = super::store_error(StoreError::Io(Error::from(ErrorKind::Other)));
        assert_eq!(broken.code(), ErrorCode::StorageFailed);
    }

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
