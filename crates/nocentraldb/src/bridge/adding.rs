//! The bridge's additions of stored files (RFC 0009, "Files"; RFC 0022,
//! "On a member" and "Large files in a browser"; NOC-853, NOC-1084).
//!
//! - `files.add` `{"space": id, "bytes": bytes, "name": text?, "type":
//!   text?}` seals the bytes into the member's store and answers the file.
//! - `files.addBegin` `{"space": id, "size": u64}` opens a file to add in
//!   parts and answers its handle; `files.addPart` `{"adding": u64,
//!   "bytes": bytes}` appends its next bytes; `files.add` with `"adding"`
//!   in place of `"bytes"` seals what the parts held, so the SDK reads a
//!   `Blob` part by part and the page never holds the whole file. A file
//!   above 1 GiB is refused at once, and a part beyond the size; and
//!   `files.addAbort` `{"adding": u64}` drops an addition the page gave
//!   up.
//!
//! **Above the cache limit** (`fileCacheLimit`, in a browser), the file
//! goes up as it is read, with no sealed copy in the store
//! (`stored_file::large`). `files.addBegin` then answers `{"adding": u64,
//! "passes": 2}`: the page sends the `Blob` part by part twice, the first
//! time with `files.addPart`, then `files.addSecond` `{"adding": u64}`,
//! then the second time with `files.addPart` again, and ends with
//! `files.add` and `"adding"`, which answers the file once the relay
//! committed it. Each call that waits for the relay, the second reading's
//! parts among them, answers `{"later": n}` and runs on its own
//! (`file_jobs`). `files.add` with `"bytes"` above the limit reads the
//! bytes twice itself.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use ncdb_core::cbor::Value;

use super::file_jobs::{Jobs, MaybeSend};
use super::files::{Issued, Readers};
use super::{Failed, entries, get, invalid, space_id};
use crate::db::{Db, lock};
use crate::error::{Error, ErrorCode};
use crate::stored_file::large::LargeAdd;
use crate::stored_file::{FileMeta, LARGEST};

/// The files the SDK adds, by their handle.
#[derive(Default)]
pub(super) struct Additions {
    small: BTreeMap<u64, Adding>,
    large: BTreeMap<u64, Slot>,
}

impl Additions {
    pub(super) fn clear(&mut self) {
        self.small.clear();
        self.large.clear();
    }
}

/// A file the SDK adds in parts: its space, the size `files.addBegin`
/// named, and the bytes so far, which never pass that size.
struct Adding {
    space: ncdb_core::ids::SpaceId,
    size: u64,
    bytes: Vec<u8>,
}

/// An add above the cache limit, taken by the call that runs on it and put
/// back when the call went well; empty once it ended.
type Slot = Arc<Mutex<Option<LargeAdd>>>;

fn ended() -> Failed {
    Failed::from(Error::new(
        ErrorCode::InvalidValue,
        crate::texts::error::STORED_FILE_ADD_ENDED,
    ))
}

/// Takes the add out of `slot`: a call that fails leaves it empty.
fn take(slot: &Slot) -> Result<LargeAdd, Failed> {
    lock_slot(slot).take().ok_or_else(ended)
}

fn lock_slot(slot: &Slot) -> std::sync::MutexGuard<'_, Option<LargeAdd>> {
    slot.lock().unwrap_or_else(|p| p.into_inner())
}

/// Runs the call `make` gives on its own where the bridge runs jobs, and
/// here otherwise.
async fn later<F, Fut>(jobs: Option<&Jobs>, make: F) -> Result<Value, Failed>
where
    F: FnOnce() -> Fut + MaybeSend + 'static,
    Fut: std::future::Future<Output = Result<Value, Failed>> + 'static,
{
    match jobs {
        Some(jobs) => Ok(jobs.start(None, make)),
        None => make().await,
    }
}

/// The `files.*` call `name` if it is one of an addition.
pub(super) async fn call(
    db: &Db,
    issued: &Issued,
    readers: &mut Readers,
    jobs: Option<&Jobs>,
    name: &str,
    args: &Value,
) -> Option<Result<Value, Failed>> {
    let answer = match name {
        "files.addPart" => part(readers, jobs, args).await,
        // The page gave the addition up, as when reading its Blob failed.
        "files.addAbort" => adding_handle(args).map(|handle| {
            readers.adding.small.remove(&handle);
            readers.adding.large.remove(&handle);
            Value::Null
        }),
        "files.addSecond" => second(readers, jobs, args).await,
        "files.addBegin" => begin(db, readers, args).await,
        "files.add" => add(db, issued, readers, jobs, args).await,
        _ => return None,
    };
    Some(answer)
}

async fn part(readers: &mut Readers, jobs: Option<&Jobs>, args: &Value) -> Result<Value, Failed> {
    let handle = adding_handle(args)?;
    let Some(Value::Bytes(part)) = get(args, "bytes") else {
        return Err(invalid(crate::texts::bridge::ADD_TAKES_BYTES));
    };
    if let Some(slot) = readers.adding.large.get(&handle).cloned() {
        let mut add = take(&slot)?;
        if !add.second_begun() {
            add.push_first(part)?;
            *lock_slot(&slot) = Some(add);
            return Ok(Value::Null);
        }
        let part = part.clone();
        return later(jobs, move || async move {
            add.push_second(&part).await?;
            *lock_slot(&slot) = Some(add);
            Ok(Value::Null)
        })
        .await;
    }
    let adding = readers
        .adding
        .small
        .get_mut(&handle)
        .ok_or_else(|| invalid(crate::texts::bridge::no_such_addition(handle)))?;
    if (adding.bytes.len() + part.len()) as u64 > adding.size {
        return Err(invalid(crate::texts::bridge::part_beyond_size(adding.size)));
    }
    adding.bytes.extend_from_slice(part);
    Ok(Value::Null)
}

async fn second(readers: &mut Readers, jobs: Option<&Jobs>, args: &Value) -> Result<Value, Failed> {
    let handle = adding_handle(args)?;
    let slot = readers
        .adding
        .large
        .get(&handle)
        .cloned()
        .ok_or_else(|| invalid(crate::texts::bridge::no_such_addition(handle)))?;
    let mut add = take(&slot)?;
    later(jobs, move || async move {
        add.second().await?;
        *lock_slot(&slot) = Some(add);
        Ok(Value::Null)
    })
    .await
}

/// The cache limit of the database, which only a browser sets.
fn cache_limit(db: &Db) -> Option<u64> {
    lock(&db.inner).loads.cache_limit
}

async fn begin(db: &Db, readers: &mut Readers, args: &Value) -> Result<Value, Failed> {
    let space = db.spaces().get(space_id(args)?).await?;
    let Some(Value::Unsigned(size)) = get(args, "size") else {
        return Err(invalid(crate::texts::bridge::ADD_BEGIN_TAKES_SIZE));
    };
    if *size > LARGEST {
        return Err(Error::new(
            ErrorCode::FileTooLarge,
            crate::texts::error::stored_file_too_large(LARGEST, *size),
        )
        .into());
    }
    readers.next += 1;
    if cache_limit(db).is_some_and(|limit| *size > limit) {
        let add = LargeAdd::begin(space.inner(), space.id().0, *size)?;
        readers
            .adding
            .large
            .insert(readers.next, Arc::new(Mutex::new(Some(add))));
        return Ok(entries([
            ("adding", Value::Unsigned(readers.next)),
            ("passes", Value::Unsigned(2)),
        ]));
    }
    readers.adding.small.insert(
        readers.next,
        Adding {
            space: space.id().0,
            size: *size,
            bytes: Vec::new(),
        },
    );
    Ok(Value::Unsigned(readers.next))
}

async fn add(
    db: &Db,
    issued: &Issued,
    readers: &mut Readers,
    jobs: Option<&Jobs>,
    args: &Value,
) -> Result<Value, Failed> {
    let space = db.spaces().get(space_id(args)?).await?;
    let handle = match get(args, "adding") {
        None => None,
        Some(_) => Some(adding_handle(args)?),
    };
    if let Some(slot) = handle.and_then(|handle| readers.adding.large.remove(&handle)) {
        // As for a small addition: a handle of another space is refused.
        let of_space = lock_slot(&slot)
            .as_ref()
            .is_none_or(|add| add.space() == space.id().0);
        if !of_space {
            let handle = handle.unwrap_or_default();
            readers.adding.large.insert(handle, slot);
            return Err(invalid(crate::texts::bridge::no_such_addition(handle)));
        }
        let add = take(&slot)?;
        let meta = meta(args, add.size())?;
        let issued = issued.clone();
        return later(jobs, move || async move {
            let file = add.finish(meta).await?;
            issued.added(&file);
            Ok(issued.give(&file))
        })
        .await;
    }
    let parts = match handle {
        None => None,
        Some(handle) => match readers.adding.small.remove(&handle) {
            Some(adding) if adding.space == space.id().0 => Some((adding.bytes, adding.size)),
            Some(other) => {
                readers.adding.small.insert(handle, other);
                return Err(invalid(crate::texts::bridge::no_such_addition(handle)));
            }
            None => return Err(invalid(crate::texts::bridge::no_such_addition(handle))),
        },
    };
    let declared = parts.as_ref().map(|(_, size)| *size);
    let bytes = match (parts, get(args, "bytes")) {
        (Some((parts, _)), None) => parts,
        (None, Some(Value::Bytes(bytes))) => bytes.clone(),
        _ => return Err(invalid(crate::texts::bridge::ADD_TAKES_BYTES)),
    };
    // Sealed at the size files.addBegin named: fewer bytes are refused.
    let meta = meta(args, declared.unwrap_or(bytes.len() as u64))?;
    // Bytes above the cache limit go up as they are read, twice, here.
    if handle.is_none() && cache_limit(db).is_some_and(|limit| meta.size > limit) {
        let mut add = LargeAdd::begin(space.inner(), space.id().0, meta.size)?;
        let issued = issued.clone();
        return later(jobs, move || async move {
            add.push_first(&bytes)?;
            add.second().await?;
            add.push_second(&bytes).await?;
            let file = add.finish(meta).await?;
            issued.added(&file);
            Ok(issued.give(&file))
        })
        .await;
    }
    let file = space.files().add(bytes.as_slice(), meta).await?;
    issued.added(&file);
    Ok(issued.give(&file))
}

fn adding_handle(args: &Value) -> Result<u64, Failed> {
    match get(args, "adding") {
        Some(Value::Unsigned(handle)) => Ok(*handle),
        _ => Err(invalid(crate::texts::bridge::no_such_addition("?"))),
    }
}

/// The meta of `files.add`, for a file of `size` bytes: its `name` and its
/// `type`.
fn meta(args: &Value, size: u64) -> Result<FileMeta, Failed> {
    let not_one = || invalid(crate::texts::bridge::ADD_TAKES_BYTES);
    let mut meta = FileMeta::new(size);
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
    Ok(meta)
}
