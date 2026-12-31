//! Stored files through the bridge (RFC 0009, "Files"; RFC 0022, "On a
//! member"; NOC-853, part 1).
//!
//! A stored file crosses to the TypeScript SDK as `{"$file": id, "space":
//! id, "size": u64, "type": text, "name": text?}`: what it shows of the
//! file, and no more. Its reference holds the file's key, which stays in
//! the worker, as the Rust SDK keeps it inside [`File`]. A write or a
//! `files.*` call that names a file finds it through the database: the
//! view keeps each object field that refers to the file
//! (`View::file_places`), and the field's value is the file with its key.
//! A page after a reload, or another tab's page that took the database
//! over, names a file as the page that read it did. The files `add`
//! returned are kept in the session too, since no field may refer to them
//! yet, and so are those a write of this session replaces or clears, so an
//! undo can write them back ([`Issued`]). A file no field refers to any longer, such as a value
//! a later write replaced or an object that moved to another space, is
//! `invalidValue`: the app reads it again.
//!
//! The calls, each with `{"space": id, "file": file}` but `add` and
//! `localSize`:
//!
//! - `files.add` `{"space": id, "bytes": bytes, "name": text?, "type":
//!   text?}`: seals the bytes into the member's store and answers the file.
//! - `files.addBegin` `{"space": id}`: opens a file to add in parts and
//!   answers its handle; `files.addPart` `{"adding": u64, "bytes": bytes}`
//!   appends its next bytes; `files.add` with `"adding"` in place of
//!   `"bytes"` seals what the parts held, so the SDK reads a `Blob` part by
//!   part and the page never holds the whole file. `files.addBegin` takes
//!   the file's `"size"` and refuses one above 1 GiB at once; a part beyond
//!   it is refused, and `files.addAbort` `{"adding": u64}` drops an
//!   addition the page gave up.
//! - `files.open`: answers `{"state": text, "size": u64, "received": u64?,
//!   "author": id?}`, the state as RFC 0009 names it.
//! - `files.read`: the bytes of a local file, checked against its
//!   reference; `fileNotLocal` or `fileDamaged` otherwise.
//! - `files.info`: `{"size": u64, "local": bool, "lastOpened": u64 |
//!   null}`, when it was last opened in milliseconds.
//! - `files.keep`, `files.release`: as the Rust SDK; answer `null`.
//! - `files.localSize` `{}`: the bytes of every stored file local here.
//! - `files.readerOpen`: opens a reader of a local file and answers its
//!   handle, a u64; `files.readerNext` `{"reader": u64, "max": u64?}` hands
//!   out its next bytes, at most `max`, 64 KiB when left out, and `null`
//!   at the end, where the reader goes; `files.readerClose` `{"reader":
//!   u64}` drops it. A reader holds plaintext and never leaves the worker.
//! - `files.saveOpen`: a reader, as `files.readerOpen` answers it, of a
//!   file local or not: one that is not local is downloaded as
//!   `files.readerNext` asks for its bytes, each chunk checked before it
//!   is handed out, and never kept on the device. While the relay cannot
//!   be reached, or when the download breaks, `files.readerNext` fails
//!   with `unavailable`; a chunk that does not open with `fileDamaged`.
//! - `files.subscribe`: answers `null`, and from then on a `{"event":
//!   "fileState", "space": id, "file": id, "state": state}` event at once
//!   and whenever the file's state changes, until `files.unsubscribe`.
//! - `files.follow` `{}`: answers `null`, and from then on a `{"event":
//!   "fileLoaded", "space": id, "file": file, "state": state}` event for
//!   each load that finishes or fails, in every space.

use std::collections::BTreeMap;
use std::io::Read;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use ncdb_core::cbor::{Key, Value};

use super::{Failed, entries, get, invalid, space_id};
use crate::db::Db;
use crate::options::FilePolicy;
use crate::stored_file::{File, FileMeta, FileState};

/// The stored files `add` returned in this session, by space and file id,
/// which no field may refer to yet: a file the page names comes back with
/// its key, which never left.
#[derive(Clone, Default)]
pub(super) struct Issued(Arc<Mutex<BTreeMap<(ncdb_core::ids::SpaceId, String), File>>>);

impl Issued {
    /// `file`, which `add` returned or a write of this session replaces or
    /// clears, kept to be named again: an app that lets the user take back
    /// a removed image writes the old file again.
    pub(super) fn added(&self, file: &File) {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert((file.holder().space, file.id().to_owned()), file.clone());
    }

    /// `file` as the TypeScript SDK holds it.
    pub(super) fn give(&self, file: &File) -> Value {
        let space = file.holder().space;
        let mut read = vec![
            ("$file", Value::Text(file.id().to_owned())),
            ("space", Value::Text(crate::id::SpaceId(space).to_string())),
            ("size", Value::Unsigned(file.size())),
            ("type", Value::Text(file.media_type().to_owned())),
        ];
        if let Some(name) = file.name() {
            read.push(("name", Value::Text(name.to_owned())));
        }
        entries(read)
    }

    /// The file `value` names: from a field of `db` that refers to it,
    /// live references first, or else as `add` returned it here.
    pub(super) fn take(&self, db: &Db, value: &Value) -> Result<File, Failed> {
        let not_one = || invalid(crate::texts::bridge::NOT_ASTORED_FILE);
        let (Some(Value::Text(id)), Ok(space)) = (get(value, "$file"), space_id(value)) else {
            return Err(not_one());
        };
        let mut file_id = [0; 32];
        if id.len() != 64
            || data_encoding::HEXLOWER
                .decode_mut(id.as_bytes(), &mut file_id)
                .is_err()
        {
            return Err(not_one());
        }
        let found = {
            let inner = db.lock();
            let file = ncdb_core::sealed_file::FileId(file_id);
            match referred(&inner, space.0, file, id)? {
                Some(found) => Some(found),
                None => unset(&inner, space.0, file)?,
            }
        };
        if let Some(file) = found {
            return Ok(file);
        }
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&(space.0, id.clone()))
            .cloned()
            .ok_or_else(|| invalid(crate::texts::bridge::stored_file_not_given_out(id)))
    }

    /// Forgets every file, as the database closes.
    pub(super) fn clear(&self) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clear();
    }
}

/// The file `id` of `space` that this device added and no write set yet,
/// from its row of `stored_files`, which keeps its reference only until a
/// write sets it (NOC-1075): another session of the database, or a core
/// that took a browser's database over, names the file the page holds.
fn unset(
    inner: &crate::db::Inner,
    space: ncdb_core::ids::SpaceId,
    file_id: ncdb_core::sealed_file::FileId,
) -> Result<Option<File>, Failed> {
    let Some(bytes) = inner
        .view
        .unset_stored_file_reference(space, file_id)
        .map_err(crate::error::storage)?
    else {
        return Ok(None);
    };
    let reference = ncdb_core::cbor::decode(&bytes)
        .ok()
        .and_then(|value| ncdb_core::file_reference::FileReference::from_value(&value).ok())
        .filter(|reference| reference.id == file_id);
    Ok(reference.map(|reference| {
        File::from_reference(reference, crate::stored_file::Holder::of(inner, space))
    }))
}

/// The file `id` as a field of `space` that refers to it gives it, live
/// references first; `None` when no field does any longer.
fn referred(
    inner: &crate::db::Inner,
    space: ncdb_core::ids::SpaceId,
    file_id: ncdb_core::sealed_file::FileId,
    id: &str,
) -> Result<Option<File>, Failed> {
    let places = inner
        .view
        .file_places(space, file_id)
        .map_err(crate::error::storage)?;
    for place in places {
        let Some(object) =
            crate::object::Object::read(inner, space, &place.collection, place.object)?
        else {
            continue;
        };
        if let Some(Some(value)) = object.fields().get(&place.field)
            && let crate::value::Repr::StoredFile(file) = &value.0
            && file.id() == id
        {
            return Ok(Some((**file).clone()));
        }
    }
    Ok(None)
}

/// The readers open in this session, by their handle: of a local file,
/// or of a file `save` downloads. Their handles, and those of additions,
/// start at random (`start::random_start`).
pub(super) struct Readers {
    open: BTreeMap<u64, Reader>,
    next: u64,
    /// The files the SDK adds in parts, by their handle.
    adding: BTreeMap<u64, Adding>,
}

/// A file the SDK adds in parts: its space, the size `files.addBegin`
/// named, and the bytes so far, which never pass that size.
struct Adding {
    space: ncdb_core::ids::SpaceId,
    size: u64,
    bytes: Vec<u8>,
}

enum Reader {
    Local(Box<crate::FileReader>),
    Saving(Saving),
}

#[cfg(not(target_arch = "wasm32"))]
type Run = Pin<Box<dyn std::future::Future<Output = Result<(), crate::Error>> + Send>>;
#[cfg(target_arch = "wasm32")]
type Run = Pin<Box<dyn std::future::Future<Output = Result<(), crate::Error>>>>;

/// A file the Rust SDK's `save` writes into `got` as it downloads it,
/// checked chunk by chunk. A job runs the save only while the SDK waits
/// for bytes and none wait, so `got` holds at most what one step of the
/// download wrote; between jobs the save rests in `run`. Its result waits
/// in `result` until `got` is handed out.
struct Saving {
    got: Arc<Mutex<std::collections::VecDeque<u8>>>,
    run: Arc<Mutex<Option<Run>>>,
    result: Arc<Mutex<Option<Result<(), crate::Error>>>>,
    /// Set when the reader is closed: the running job drops the save.
    cancel: super::file_jobs::Cancel,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// At most `max` of the bytes in `got`.
fn drained(got: &Mutex<std::collections::VecDeque<u8>>, max: usize) -> Vec<u8> {
    let mut got = lock(got);
    let n = got.len().min(max);
    got.drain(..n).collect()
}

impl Saving {
    // In a browser the save is not `Send`, and needs not be: the worker
    // runs every job on its one thread.
    #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
    fn new(got: Arc<Mutex<std::collections::VecDeque<u8>>>, run: Run) -> Saving {
        Saving {
            got,
            run: Arc::new(Mutex::new(Some(run))),
            result: Arc::new(Mutex::new(None)),
            cancel: Default::default(),
        }
    }

    /// The next chunk at once when one waits, the end or the failure when
    /// the save is over, or else a job that runs the save until a chunk or
    /// the end comes.
    fn next(&self, max: usize, jobs: Option<&super::file_jobs::Jobs>) -> Option<Value> {
        let chunk = drained(&self.got, max);
        if !chunk.is_empty() {
            return Some(Value::Bytes(chunk));
        }
        if lock(&self.result).is_some() {
            return None;
        }
        let jobs = jobs?;
        let (got, run, result) = (self.got.clone(), self.run.clone(), self.result.clone());
        Some(jobs.start(Some(self.cancel.clone()), move || async move {
            let mut running = lock(&run).take();
            if let Some(save) = running.as_mut() {
                let ended = std::future::poll_fn(|cx| match save.as_mut().poll(cx) {
                    std::task::Poll::Ready(ended) => std::task::Poll::Ready(Some(ended)),
                    std::task::Poll::Pending if lock(&got).is_empty() => std::task::Poll::Pending,
                    std::task::Poll::Pending => std::task::Poll::Ready(None),
                })
                .await;
                match ended {
                    Some(ended) => *lock(&result) = Some(ended),
                    None => *lock(&run) = running,
                }
            }
            let chunk = drained(&got, max);
            if !chunk.is_empty() {
                return Ok(Value::Bytes(chunk));
            }
            match lock(&result).as_ref() {
                Some(Ok(())) | None => Ok(Value::Null),
                Some(Err(error)) => Err(Failed::from(error.clone())),
            }
        }))
    }
}

/// The sink of a [`Saving`].
struct Got(Arc<Mutex<std::collections::VecDeque<u8>>>);

impl std::io::Write for Got {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Default for Readers {
    fn default() -> Readers {
        Readers {
            open: BTreeMap::new(),
            next: super::start::random_start(),
            adding: BTreeMap::new(),
        }
    }
}

impl Readers {
    /// Drops every reader, as the database closes.
    pub(super) fn clear(&mut self) {
        self.open.clear();
        self.adding.clear();
    }

    fn insert(&mut self, reader: Reader) -> Value {
        self.next += 1;
        self.open.insert(self.next, reader);
        Value::Unsigned(self.next)
    }

    fn next(
        &mut self,
        args: &Value,
        jobs: Option<&super::file_jobs::Jobs>,
    ) -> Result<Value, Failed> {
        let handle = reader_handle(args)?;
        let max = match get(args, "max") {
            Some(Value::Unsigned(max)) if *max > 0 => usize::try_from(*max).unwrap_or(usize::MAX),
            _ => READ_AT_MOST,
        };
        let max = max.min(READ_AT_MOST * 16);
        let reader = self
            .open
            .get_mut(&handle)
            .ok_or_else(|| invalid(crate::texts::bridge::no_such_reader(handle)))?;
        let reader = match reader {
            Reader::Local(reader) => reader,
            Reader::Saving(saving) => {
                if let Some(answer) = saving.next(max, jobs) {
                    return Ok(answer);
                }
                // The save is over and handed out: its end, or its failure.
                let ended = lock(&saving.result).take();
                self.open.remove(&handle);
                return match ended {
                    Some(Err(error)) => Err(error.into()),
                    _ => Ok(Value::Null),
                };
            }
        };
        let mut chunk = vec![0; max];
        let n = loop {
            match reader.read(&mut chunk) {
                Ok(n) => break n,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => {
                    self.open.remove(&handle);
                    return Err(read_failed(error));
                }
            }
        };
        if n == 0 {
            self.open.remove(&handle);
            return Ok(Value::Null);
        }
        chunk.truncate(n);
        Ok(Value::Bytes(chunk))
    }
}

/// What `files.readerNext` hands out when the SDK names no `max`.
const READ_AT_MOST: usize = 64 * 1024;

fn reader_handle(args: &Value) -> Result<u64, Failed> {
    match get(args, "reader") {
        Some(Value::Unsigned(handle)) => Ok(*handle),
        _ => Err(invalid(crate::texts::bridge::no_such_reader("?"))),
    }
}

/// A read of a local file that failed: its bytes do not open with its
/// reference, or the database closed.
fn read_failed(error: std::io::Error) -> Failed {
    let code = match error.kind() {
        std::io::ErrorKind::InvalidData => crate::ErrorCode::FileDamaged,
        std::io::ErrorKind::NotConnected => crate::ErrorCode::Unavailable,
        _ => crate::ErrorCode::StorageFailed,
    };
    Failed::from(crate::Error::new(code, error.to_string()))
}

/// The `files.*` call `name`; `watches` are the open database's.
pub(super) async fn call(
    db: &Db,
    issued: &Issued,
    readers: &mut Readers,
    watches: Option<&super::file_watches::Watches>,
    jobs: Option<&super::file_jobs::Jobs>,
    name: &str,
    args: &Value,
) -> Result<Value, Failed> {
    match name {
        "files.addPart" => {
            let handle = adding_handle(args)?;
            let Some(Value::Bytes(part)) = get(args, "bytes") else {
                return Err(invalid(crate::texts::bridge::ADD_TAKES_BYTES));
            };
            let adding = readers
                .adding
                .get_mut(&handle)
                .ok_or_else(|| invalid(crate::texts::bridge::no_such_addition(handle)))?;
            if (adding.bytes.len() + part.len()) as u64 > adding.size {
                return Err(invalid(crate::texts::bridge::part_beyond_size(adding.size)));
            }
            adding.bytes.extend_from_slice(part);
            return Ok(Value::Null);
        }
        // The page gave the addition up, as when reading its Blob failed.
        "files.addAbort" => {
            readers.adding.remove(&adding_handle(args)?);
            return Ok(Value::Null);
        }
        // By the space and the id alone: a file whose field another device
        // replaced since no longer resolves, and its watch must still go.
        "files.unsubscribe" => {
            if let (Some(watches), Some(Value::Text(id)), Ok(space)) = (
                watches,
                get(args, "file").and_then(|file| get(file, "$file")),
                space_id(get(args, "file").unwrap_or(&Value::Null)),
            ) {
                watches.guard().files.remove(&(space.0, id.clone()));
            }
            return Ok(Value::Null);
        }
        "files.readerNext" => return readers.next(args, jobs),
        "files.readerClose" => {
            if let Some(Reader::Saving(saving)) = readers.open.remove(&reader_handle(args)?) {
                saving
                    .cancel
                    .store(true, std::sync::atomic::Ordering::Release);
                if let Some(jobs) = jobs {
                    jobs.wake();
                }
            }
            return Ok(Value::Null);
        }
        _ => {}
    }
    if name == "files.localSize" {
        return Ok(Value::Unsigned(db.files().local_size().await?));
    }
    if name == "files.follow" {
        if let Some(watches) = watches {
            watches.guard().loads = Some(Box::new(db.files().subscribe()));
        }
        return Ok(Value::Null);
    }
    let space = db.spaces().get(space_id(args)?).await?;
    let files = space.files();
    if name == "files.addBegin" {
        let Some(Value::Unsigned(size)) = get(args, "size") else {
            return Err(invalid(crate::texts::bridge::ADD_BEGIN_TAKES_SIZE));
        };
        if *size > crate::stored_file::LARGEST {
            return Err(crate::Error::new(
                crate::ErrorCode::FileTooLarge,
                crate::texts::error::stored_file_too_large(crate::stored_file::LARGEST, *size),
            )
            .into());
        }
        readers.next += 1;
        readers.adding.insert(
            readers.next,
            Adding {
                space: space.id().0,
                size: *size,
                bytes: Vec::new(),
            },
        );
        return Ok(Value::Unsigned(readers.next));
    }
    if name == "files.add" {
        let parts = match get(args, "adding") {
            None => None,
            Some(_) => {
                let handle = adding_handle(args)?;
                match readers.adding.remove(&handle) {
                    Some(adding) if adding.space == space.id().0 => {
                        Some((adding.bytes, adding.size))
                    }
                    Some(other) => {
                        readers.adding.insert(handle, other);
                        return Err(invalid(crate::texts::bridge::no_such_addition(handle)));
                    }
                    None => return Err(invalid(crate::texts::bridge::no_such_addition(handle))),
                }
            }
        };
        let declared = parts.as_ref().map(|(_, size)| *size);
        let (bytes, mut meta) = added(args, parts.map(|(bytes, _)| bytes))?;
        // Sealed at the size files.addBegin named: fewer bytes are refused.
        if let Some(size) = declared {
            meta.size = size;
        }
        let file = files.add(bytes.as_slice(), meta).await?;
        issued.added(&file);
        return Ok(issued.give(&file));
    }
    let file = issued.take(db, get(args, "file").unwrap_or(&Value::Null))?;
    match name {
        "files.open" => Ok(state(&files.open(&file).await?, file.size())),
        "files.read" => {
            let mut reader = files.reader(&file).await?;
            let mut bytes = Vec::with_capacity(usize::try_from(file.size()).unwrap_or(0));
            reader.read_to_end(&mut bytes).map_err(read_failed)?;
            Ok(Value::Bytes(bytes))
        }
        "files.readerOpen" => {
            let reader = files.reader(&file).await?;
            Ok(readers.insert(Reader::Local(Box::new(reader))))
        }
        "files.saveOpen" => {
            let got = Arc::new(Mutex::new(std::collections::VecDeque::new()));
            let sink = Got(got.clone());
            let space = space.clone();
            let run: Run = Box::pin(async move { space.files().save(&file, sink).await });
            Ok(readers.insert(Reader::Saving(Saving::new(got, run))))
        }
        "files.info" => {
            let info = files.info(&file).await?;
            Ok(entries([
                ("size", Value::Unsigned(info.size)),
                ("local", Value::Bool(info.local)),
                (
                    "lastOpened",
                    info.last_opened
                        .map_or(Value::Null, |at| millis(at.as_millis())),
                ),
            ]))
        }
        // A keep may wait for as long as the relay does not hold the file,
        // or the device is offline: it runs on its own.
        "files.keep" => match jobs {
            Some(jobs) => {
                let space = space.clone();
                Ok(jobs.start(None, move || async move {
                    space.files().keep(&file).await?;
                    Ok(Value::Null)
                }))
            }
            None => {
                files.keep(&file).await?;
                Ok(Value::Null)
            }
        },
        "files.release" => {
            files.release(&file).await?;
            Ok(Value::Null)
        }
        "files.subscribe" => {
            if let Some(watches) = watches {
                let key = (file.holder().space, file.id().to_owned());
                let stream = Box::new(files.subscribe(&file));
                watches.guard().files.insert(key, (file.size(), stream));
            }
            Ok(Value::Null)
        }
        other => Err(invalid(crate::texts::bridge::no_such_call(other))),
    }
}

fn adding_handle(args: &Value) -> Result<u64, Failed> {
    match get(args, "adding") {
        Some(Value::Unsigned(handle)) => Ok(*handle),
        _ => Err(invalid(crate::texts::bridge::no_such_addition("?"))),
    }
}

/// The bytes and the meta of `files.add`: its `bytes`, or the `parts` of
/// its addition.
fn added(args: &Value, parts: Option<Vec<u8>>) -> Result<(Vec<u8>, FileMeta), Failed> {
    let not_one = || invalid(crate::texts::bridge::ADD_TAKES_BYTES);
    let bytes = match (parts, get(args, "bytes")) {
        (Some(parts), None) => parts,
        (None, Some(Value::Bytes(bytes))) => bytes.clone(),
        _ => return Err(not_one()),
    };
    let mut meta = FileMeta::new(bytes.len() as u64);
    match get(args, "name") {
        Some(Value::Text(name)) => meta = meta.name(name.clone()),
        None | Some(Value::Null) => {}
        Some(_) => return Err(not_one()),
    }
    match get(args, "type") {
        Some(Value::Text(media_type)) => meta = meta.media_type(media_type.clone()),
        None | Some(Value::Null) => {}
        Some(_) => return Err(not_one()),
    }
    Ok((bytes, meta))
}

/// A point in time in milliseconds, as a read gives one.
fn millis(n: i64) -> Value {
    match n {
        n if n >= 0 => Value::Unsigned(n.unsigned_abs()),
        n => Value::Negative((-1 - n).unsigned_abs()),
    }
}

/// A file's state as `files.open` answers it, and a `fileState` event
/// carries it.
pub(super) fn state(state: &FileState, size: u64) -> Value {
    let mut map: BTreeMap<Key, Value> = BTreeMap::new();
    let mut put = |key: &str, value: Value| {
        map.insert(Key::Text(key.into()), value);
    };
    put("size", Value::Unsigned(size));
    let name = match state {
        FileState::Here => "here",
        FileState::Remote => "remote",
        FileState::Fetching { received, size } => {
            put("received", Value::Unsigned(*received));
            put("size", Value::Unsigned(*size));
            "fetching"
        }
        FileState::Waiting => "waiting",
        FileState::Damaged { author } => {
            put("author", Value::Text(author.to_string()));
            "damaged"
        }
    };
    put("state", Value::Text(name.into()));
    Value::Map(map)
}

/// The file policy `open` asks for: `files: "all"` keeps every stored file
/// local (RFC 0009, "Files"); left out, the SDK's default.
pub(super) fn policy(args: &Value) -> Result<Option<FilePolicy>, Failed> {
    match get(args, "files") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Text(all)) if all == "all" => Ok(Some(FilePolicy::All)),
        Some(_) => Err(invalid(crate::texts::bridge::FILES_IS_ALL)),
    }
}

/// The largest stored file a browser keeps, 100 MiB, unless `open` names
/// another `fileCacheLimit` (RFC 0022, "Large files in a browser").
pub(super) const CACHE_LIMIT: u64 = 104_857_600;

/// The cache limit `open` asks for: `fileCacheLimit` in bytes, and in a
/// browser [`CACHE_LIMIT`] when left out. Natively, as in the tests of
/// the bridge, only one `open` names; a Tauri app opens elsewhere
/// (`bridge::native`) and keeps any file.
pub(super) fn cache_limit(args: &Value) -> Result<Option<u64>, Failed> {
    match get(args, "fileCacheLimit") {
        None | Some(Value::Null) if cfg!(target_arch = "wasm32") => Ok(Some(CACHE_LIMIT)),
        None | Some(Value::Null) => Ok(None),
        Some(Value::Unsigned(limit)) => Ok(Some(*limit)),
        Some(_) => Err(invalid(crate::texts::bridge::FILE_CACHE_LIMIT_IS_BYTES)),
    }
}

/// Forgets the files and readers `bridge` gave out, as its database
/// closes, and in a browser closes the store's handles on OPFS first, so
/// that they are free before the tab reports that it gave the database up
/// (NOC-853).
pub(super) fn close(bridge: &mut super::Bridge) {
    #[cfg(target_arch = "wasm32")]
    if let Some(db) = &bridge.db {
        crate::stored_file::give_up(&db.inner);
    }
    bridge.files.clear();
    bridge.readers.clear();
}
