//! Stored files through the bridge (RFC 0009, "Files"; RFC 0022, "On a
//! member"; NOC-853, part 1).
//!
//! A stored file crosses to the TypeScript SDK as `{"$file": id, "space":
//! id, "size": u64, "type": text, "name": text?}`: what it shows of the
//! file, and no more. Its reference holds the file's key, which stays in
//! the worker, as the Rust SDK keeps it inside [`File`]: the bridge keeps
//! each file it gave out, from `files.add` or a read, under its space and
//! its id, and a write or a `files.*` call that names the file takes it
//! from there ([`Issued`]). A file the session never gave out, such as
//! one a page kept from before a reload, is `invalidValue`.
//!
//! The calls, each with `{"space": id, "file": file}` but `add` and
//! `localSize`:
//!
//! - `files.add` `{"space": id, "bytes": bytes, "name": text?, "type":
//!   text?}`: seals the bytes into the member's store and answers the file.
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
use std::task::{Context, Waker};

use futures_core::Stream;

use ncdb_core::cbor::{Key, Value};

use super::{Failed, entries, get, invalid, space_id};
use crate::db::Db;
use crate::options::FilePolicy;
use crate::stored_file::{File, FileMeta, FileState};

/// The stored files this session gave out, by space and file id, so that
/// a file the page names comes back with its key, which never left.
#[derive(Clone, Default)]
pub(super) struct Issued(Arc<Mutex<BTreeMap<(ncdb_core::ids::SpaceId, String), File>>>);

impl Issued {
    /// `file` as the TypeScript SDK holds it, kept to be named again.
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
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert((space, file.id().to_owned()), file.clone());
        entries(read)
    }

    /// The file `value` names, as this session gave it out.
    pub(super) fn take(&self, value: &Value) -> Result<File, Failed> {
        let not_one = || invalid(crate::texts::bridge::NOT_ASTORED_FILE);
        let (Some(Value::Text(id)), Ok(space)) = (get(value, "$file"), space_id(value)) else {
            return Err(not_one());
        };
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

/// The readers of local files open in this session, by their handle.
#[derive(Default)]
pub(super) struct Readers {
    open: BTreeMap<u64, crate::FileReader>,
    next: u64,
}

impl Readers {
    /// Drops every reader, as the database closes.
    pub(super) fn clear(&mut self) {
        self.open.clear();
    }

    fn next(&mut self, args: &Value) -> Result<Value, Failed> {
        let handle = reader_handle(args)?;
        let max = match get(args, "max") {
            Some(Value::Unsigned(max)) if *max > 0 => usize::try_from(*max).unwrap_or(usize::MAX),
            _ => READ_AT_MOST,
        };
        let reader = self
            .open
            .get_mut(&handle)
            .ok_or_else(|| invalid(crate::texts::bridge::no_such_reader(handle)))?;
        let mut chunk = vec![0; max.min(READ_AT_MOST * 16)];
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
    watches: Option<&Watches>,
    name: &str,
    args: &Value,
) -> Result<Value, Failed> {
    match name {
        "files.readerNext" => return readers.next(args),
        "files.readerClose" => {
            readers.open.remove(&reader_handle(args)?);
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
    if name == "files.add" {
        let (bytes, meta) = added(args)?;
        let file = files.add(bytes.as_slice(), meta).await?;
        return Ok(issued.give(&file));
    }
    let file = issued.take(get(args, "file").unwrap_or(&Value::Null))?;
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
            readers.next += 1;
            readers.open.insert(readers.next, reader);
            Ok(Value::Unsigned(readers.next))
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
        "files.keep" => {
            files.keep(&file).await?;
            Ok(Value::Null)
        }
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
        "files.unsubscribe" => {
            if let Some(watches) = watches {
                let key = (file.holder().space, file.id().to_owned());
                watches.guard().files.remove(&key);
            }
            Ok(Value::Null)
        }
        other => Err(invalid(crate::texts::bridge::no_such_call(other))),
    }
}

/// The bytes and the meta of `files.add`.
fn added(args: &Value) -> Result<(Vec<u8>, FileMeta), Failed> {
    let not_one = || invalid(crate::texts::bridge::ADD_TAKES_BYTES);
    let Some(Value::Bytes(bytes)) = get(args, "bytes") else {
        return Err(not_one());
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
    Ok((bytes.clone(), meta))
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

type States = Box<dyn Stream<Item = FileState> + Unpin + Send>;
type Loads = Box<dyn Stream<Item = crate::FileEvent> + Unpin + Send>;

/// The file events the SDK follows: each subscribed file's state and the
/// database's loads, with the events taken from them and not yet sent.
#[derive(Clone)]
pub(super) struct Watches(Arc<Mutex<Followed>>);

#[derive(Default)]
pub(super) struct Followed {
    /// Each subscribed file's states, with its size, by space and file id.
    files: BTreeMap<(ncdb_core::ids::SpaceId, String), (u64, States)>,
    /// The database's loads, once `files.follow` asked for them.
    loads: Option<Loads>,
    /// The events taken from the streams, not yet sent.
    ready: Vec<Value>,
    /// How a loaded file goes to the SDK.
    issued: Issued,
}

impl Watches {
    /// The watches of a database whose files go out through `issued`.
    pub(super) fn new(issued: Issued) -> Watches {
        Watches(Arc::new(Mutex::new(Followed {
            issued,
            ..Followed::default()
        })))
    }

    fn guard(&self) -> std::sync::MutexGuard<'_, Followed> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Whether an event waits; each stream wakes `waker` on its next one.
    pub(super) fn changed(&self, waker: &Waker) -> bool {
        let mut followed = self.guard();
        followed.poll(waker);
        !followed.ready.is_empty()
    }

    /// The events since the last take, in order.
    pub(super) fn take(&self) -> Vec<Value> {
        let mut followed = self.guard();
        followed.poll(Waker::noop());
        std::mem::take(&mut followed.ready)
    }
}

impl Followed {
    /// Moves every event the streams hold into `ready`.
    fn poll(&mut self, waker: &Waker) {
        let mut cx = Context::from_waker(waker);
        let Followed {
            files,
            loads,
            ready,
            issued,
        } = self;
        for ((space, id), (size, states)) in files.iter_mut() {
            while let std::task::Poll::Ready(Some(now)) = Pin::new(&mut *states).poll_next(&mut cx)
            {
                ready.push(entries([
                    ("event", Value::Text("fileState".into())),
                    ("space", Value::Text(crate::id::SpaceId(*space).to_string())),
                    ("file", Value::Text(id.clone())),
                    ("state", state(&now, *size)),
                ]));
            }
        }
        if let Some(stream) = loads {
            while let std::task::Poll::Ready(Some(event)) =
                Pin::new(&mut *stream).poll_next(&mut cx)
            {
                ready.push(entries([
                    ("event", Value::Text("fileLoaded".into())),
                    ("space", Value::Text(event.space.to_string())),
                    ("file", issued.give(&event.file)),
                    ("state", state(&event.state, event.file.size())),
                ]));
            }
        }
    }
}
