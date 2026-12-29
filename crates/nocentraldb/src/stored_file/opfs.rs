//! A browser's store of stored files on OPFS (RFC 0022, "On a member";
//! pm, 2026-12-29, NOC-853): the folder `.nocentraldb-files/<name>` of the
//! origin's private file system, holding the core's names.
//!
//! The core's store is synchronous, and in OPFS only a sync access
//! handle's read, write, truncate and size are: finding, creating,
//! renaming, removing and listing a file are not. So every call that
//! touches the store is framed by two asynchronous steps. [`Opfs::prepare`]
//! opens the handles of the names the call touches, before it; a name
//! the folder does not hold is prepared as absent. The call then runs on
//! [`OpfsStorage`], which reads and writes through those handles, keeps
//! the bytes of a file it creates in memory, and records its renames and
//! removes. [`Opfs::settle`] does what it recorded, before the call
//! answers: renames and removes, then the files it created. A name no
//! step prepared is an error, so a missed preparation shows in a test
//! instead of reaching OPFS.
//!
//! No handle is held for a file at rest. A lease from `prepare` keeps its
//! handles open, shared with every other lease of the same name, and the
//! last lease closes them; an add, a download or a reader holds its lease
//! for as long as it runs. A handle another worker still holds, as a tab
//! that just closed may in WebKit, is asked for again after a short pause,
//! up to a bound; then the call fails with `storageFailed`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::rc::Rc;
use std::time::Duration;

use ncdb_core::file_store::{Storage, layout};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    DomException, FileSystemDirectoryHandle, FileSystemFileHandle, FileSystemGetDirectoryOptions,
    FileSystemGetFileOptions, FileSystemReadWriteOptions, FileSystemSyncAccessHandle,
};

/// How often a handle another worker holds is asked for again, and the
/// first pause; each pause doubles, up to about two seconds in all.
const RETRIES: u32 = 8;
const FIRST_PAUSE: Duration = Duration::from_millis(10);

/// The store of one database on OPFS, shared by its storage and its
/// leases. Its state holds JavaScript objects, which stay in the worker
/// that made them: it lives in this thread's registry, and the store holds
/// only its number, so that the database stays `Send` as on every target.
pub(crate) struct Opfs(u64);

/// A store's state in the registry, with how many handles of it are alive.
type Registered = (Rc<RefCell<State>>, usize);

thread_local! {
    /// The state of each store of this worker, with how many handles of it
    /// are alive.
    static STATES: RefCell<BTreeMap<u64, Registered>> =
        const { RefCell::new(BTreeMap::new()) };
}

impl Opfs {
    fn register(state: State) -> Opfs {
        STATES.with(|states| {
            let mut states = states.borrow_mut();
            let id = states.keys().next_back().map_or(1, |last| last + 1);
            states.insert(id, (Rc::new(RefCell::new(state)), 1));
            Opfs(id)
        })
    }

    fn state(&self) -> Rc<RefCell<State>> {
        STATES.with(|states| {
            Rc::clone(
                &states
                    .borrow()
                    .get(&self.0)
                    .expect("a store that is alive")
                    .0,
            )
        })
    }
}

impl Clone for Opfs {
    fn clone(&self) -> Opfs {
        STATES.with(|states| {
            if let Some((_, count)) = states.borrow_mut().get_mut(&self.0) {
                *count += 1;
            }
        });
        Opfs(self.0)
    }
}

impl Drop for Opfs {
    /// The last handle of a store forgets its state; its leases are gone
    /// by then, and each closed its handles.
    fn drop(&mut self) {
        STATES.with(|states| {
            let mut states = states.borrow_mut();
            if let Some((_, count)) = states.get_mut(&self.0) {
                *count -= 1;
                if *count == 0 {
                    states.remove(&self.0);
                }
            }
        });
    }
}

struct State {
    /// The database's name, and its folder once a call found it.
    name: String,
    folder: Option<FileSystemDirectoryHandle>,
    /// Whether this opening's tidying has begun.
    tidying: bool,
    /// Whether the database was given up: every handle is closed, and no
    /// call prepares one again.
    closed: bool,
    /// Each prepared name, and the entry it names now.
    names: BTreeMap<String, u64>,
    entries: BTreeMap<u64, Entry>,
    next: u64,
    /// What the calls since the last settling recorded, in order.
    ops: Vec<Op>,
}

/// A file as the calls see it.
#[derive(Default)]
struct Entry {
    /// The file on OPFS and its open handle, while the folder holds it.
    file: Option<(FileSystemFileHandle, FileSystemSyncAccessHandle)>,
    /// The bytes of a file a call created, until settling writes them.
    created: Option<Vec<u8>>,
    /// The size of a file a call renamed, closed until settling moves it
    /// and opens it under its new name.
    moved: Option<u64>,
    /// How many leases hold it.
    leases: usize,
}

impl Entry {
    fn exists(&self) -> bool {
        self.file.is_some() || self.created.is_some() || self.moved.is_some()
    }
}

/// A rename or remove a call recorded, with the file it acts on.
enum Op {
    Rename {
        to: String,
        file: FileSystemFileHandle,
    },
    Remove {
        name: String,
        file: Option<FileSystemFileHandle>,
    },
}

/// Keeps the handles of the names it was prepared for open until it is
/// dropped.
pub(crate) struct Lease {
    opfs: Opfs,
    entries: Vec<u64>,
}

impl Lease {
    /// Holds what `other` holds as well, for as long as this lives.
    pub(crate) fn join(&mut self, mut other: Lease) {
        self.entries.append(&mut other.entries);
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let shared = self.opfs.state();
        let mut state = shared.borrow_mut();
        for id in std::mem::take(&mut self.entries) {
            if let Some(entry) = state.entries.get_mut(&id) {
                entry.leases = entry.leases.saturating_sub(1);
            }
        }
        state.release();
    }
}

impl State {
    /// Closes and forgets each entry no lease holds and no settling needs.
    fn release(&mut self) {
        if !self.ops.is_empty() {
            return;
        }
        let idle: Vec<u64> = self
            .entries
            .iter()
            .filter(|(_, entry)| {
                entry.leases == 0 && entry.created.is_none() && entry.moved.is_none()
            })
            .map(|(id, _)| *id)
            .collect();
        for id in idle {
            if let Some(entry) = self.entries.remove(&id)
                && let Some((_, handle)) = entry.file
            {
                handle.close();
            }
        }
        let entries = &self.entries;
        self.names.retain(|_, id| entries.contains_key(id));
    }

    fn entry(&self, name: &str) -> io::Result<&Entry> {
        self.names
            .get(name)
            .and_then(|id| self.entries.get(id))
            .ok_or_else(|| not_prepared(name))
    }

    fn entry_mut(&mut self, name: &str) -> io::Result<&mut Entry> {
        match self.names.get(name) {
            Some(id) => self.entries.get_mut(id).ok_or_else(|| not_prepared(name)),
            None => Err(not_prepared(name)),
        }
    }

    /// The entry `name` names, a new absent one if none does.
    fn entry_or_new(&mut self, name: &str) -> u64 {
        if let Some(id) = self.names.get(name) {
            return *id;
        }
        self.next += 1;
        let id = self.next;
        self.entries.insert(id, Entry::default());
        self.names.insert(name.to_owned(), id);
        id
    }
}

fn not_prepared(name: &str) -> io::Error {
    io::Error::other(crate::texts::error::opfs_not_prepared(name))
}

impl Opfs {
    /// The store of the database `name`, in `.nocentraldb-files/<name>`;
    /// nothing on OPFS is touched until the first call.
    pub(crate) fn new(name: &str) -> Opfs {
        Opfs::register(State {
            name: name.to_owned(),
            folder: None,
            tidying: false,
            closed: false,
            names: BTreeMap::new(),
            entries: BTreeMap::new(),
            next: 0,
            ops: Vec::new(),
        })
    }

    /// The store of the database `name`, its folder found or created.
    #[cfg(test)]
    pub(crate) async fn open(name: &str) -> io::Result<Opfs> {
        let opfs = Opfs::new(name);
        opfs.folder().await?;
        Ok(opfs)
    }

    /// The database's folder, created when it is not there yet.
    async fn folder(&self) -> io::Result<FileSystemDirectoryHandle> {
        if let Some(folder) = self.state().borrow().folder.clone() {
            return Ok(folder);
        }
        let name = self.state().borrow().name.clone();
        let mut folder = root().await?;
        for part in layout::browser_directory(&name).split('/') {
            folder = directory(&folder, part, true).await?.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    crate::texts::error::OPFS_FOLDER_UNAVAILABLE,
                )
            })?;
        }
        self.state().borrow_mut().folder = Some(folder.clone());
        Ok(folder)
    }

    /// Closes every handle of the store and refuses every later
    /// preparation: the database was given up, and the next core, in this
    /// worker or another tab, opens the files at once instead of waiting
    /// for work of this one that still runs, such as its tidying.
    pub(crate) fn close(&self) {
        let shared = self.state();
        let mut state = shared.borrow_mut();
        state.closed = true;
        state.ops.clear();
        for (_, entry) in std::mem::take(&mut state.entries) {
            if let Some((_, handle)) = entry.file {
                handle.close();
            }
        }
        state.names.clear();
    }

    /// Whether this is the first call of the opening, whose tidying is to
    /// begin after it; true only once.
    pub(crate) fn begin_tidying(&self) -> bool {
        !std::mem::replace(&mut self.state().borrow_mut().tidying, true)
    }

    /// Creates `name` empty on OPFS, where it was prepared as absent, and
    /// opens it, so that the writes of an add or a download that follow
    /// go through its handle instead of into memory.
    pub(crate) async fn create(&self, name: &str) -> io::Result<()> {
        let absent = {
            let shared = self.state();
            let state = shared.borrow();
            !state.entry(name)?.exists()
        };
        if !absent {
            return Ok(());
        }
        let folder = self.folder().await?;
        let opened = create_file(&folder, name, &[]).await?;
        let shared = self.state();
        let mut state = shared.borrow_mut();
        match state.entry_mut(name) {
            Ok(entry) if !entry.exists() => entry.file = Some(opened),
            _ => opened.1.close(),
        }
        Ok(())
    }

    /// The synchronous storage the core's store works on.
    pub(crate) fn storage(&self) -> OpfsStorage {
        OpfsStorage(self.clone())
    }

    /// Opens the handles of `names` for the next call, each shared with
    /// the leases that hold it already; a name the folder does not hold is
    /// prepared as absent.
    pub(crate) async fn prepare(&self, names: &[String]) -> io::Result<Lease> {
        if self.state().borrow().closed {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                crate::texts::error::OPFS_GIVEN_UP,
            ));
        }
        let mut lease = Lease {
            opfs: self.clone(),
            entries: Vec::new(),
        };
        for name in names {
            let known = self.state().borrow().names.get(name).copied();
            let id = match known {
                Some(id) => id,
                None => {
                    let folder = self.folder().await?;
                    let file = open_file(&folder, name).await?;
                    // Another call may have prepared it meanwhile, or the
                    // database was given up.
                    let shared = self.state();
                    let mut state = shared.borrow_mut();
                    if state.closed {
                        if let Some((_, handle)) = file {
                            handle.close();
                        }
                        return Err(io::Error::new(
                            io::ErrorKind::NotConnected,
                            crate::texts::error::OPFS_GIVEN_UP,
                        ));
                    }
                    match state.names.get(name).copied() {
                        Some(id) => {
                            if let Some((_, handle)) = file {
                                handle.close();
                            }
                            id
                        }
                        None => {
                            let id = state.entry_or_new(name);
                            if let Some(entry) = state.entries.get_mut(&id) {
                                entry.file = file;
                            }
                            id
                        }
                    }
                }
            };
            if let Some(entry) = self.state().borrow_mut().entries.get_mut(&id) {
                entry.leases += 1;
            }
            lease.entries.push(id);
        }
        Ok(lease)
    }

    /// Does what the calls since the last settling recorded: their renames
    /// and removes in order, then writes each file they created and opens
    /// it. A file that cannot be written fails it, with `storageFull`'s
    /// kind when the quota is full.
    pub(crate) async fn settle(&self) -> io::Result<()> {
        if self.state().borrow().ops.is_empty() && !self.has_created() {
            self.state().borrow_mut().release();
            return Ok(());
        }
        let folder = self.folder().await?;
        let ops = std::mem::take(&mut self.state().borrow_mut().ops);
        let mut failed = None;
        for op in ops {
            let done = match op {
                Op::Rename { to, file } => move_file(&folder, &file, &to).await,
                Op::Remove { name, file } => match file {
                    Some(_) => remove(&folder, &name).await,
                    None => Ok(()),
                },
            };
            if let Err(error) = done {
                failed.get_or_insert(error);
            }
        }
        // The files the calls renamed, opened again under their new names
        // for the leases that hold them.
        let moved: Vec<(String, u64, bool)> = {
            let shared = self.state();
            let state = shared.borrow();
            state
                .names
                .iter()
                .filter_map(|(name, id)| {
                    let entry = state.entries.get(id)?;
                    entry.moved.map(|_| (name.clone(), *id, entry.leases > 0))
                })
                .collect()
        };
        for (name, id, held) in moved {
            let file = match held {
                true => match open_file(&folder, &name).await {
                    Ok(file) => file,
                    Err(error) => {
                        failed.get_or_insert(error);
                        None
                    }
                },
                false => None,
            };
            let shared = self.state();
            let mut state = shared.borrow_mut();
            if let Some(entry) = state.entries.get_mut(&id) {
                entry.moved = None;
                entry.file = file;
            }
        }
        // The files the calls created, under the names they have now.
        let created: Vec<(String, Vec<u8>)> = {
            let shared = self.state();
            let mut state = shared.borrow_mut();
            let State { names, entries, .. } = &mut *state;
            names
                .iter()
                .filter_map(|(name, id)| {
                    let entry = entries.get_mut(id)?;
                    entry.created.take().map(|bytes| (name.clone(), bytes))
                })
                .collect()
        };
        for (name, bytes) in created {
            match create_file(&folder, &name, &bytes).await {
                Ok(opened) => {
                    let shared = self.state();
                    let mut state = shared.borrow_mut();
                    let id = state.entry_or_new(&name);
                    if let Some(entry) = state.entries.get_mut(&id) {
                        entry.file = Some(opened);
                    }
                }
                Err(error) => {
                    failed.get_or_insert(error);
                }
            }
        }
        self.state().borrow_mut().release();
        match failed {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn has_created(&self) -> bool {
        self.state()
            .borrow()
            .entries
            .values()
            .any(|entry| entry.created.is_some())
    }

    /// Every name the folder holds, at the moment each is listed.
    pub(crate) async fn list(&self) -> io::Result<Vec<String>> {
        let folder = self.folder().await?;
        let mut names = Vec::new();
        for (space, kind) in entries(&folder).await? {
            if kind != "directory" {
                continue;
            }
            let Some(inner) = directory(&folder, &space, false).await? else {
                continue;
            };
            for (file, kind) in entries(&inner).await? {
                if kind == "file" {
                    names.push(format!("{space}/{file}"));
                }
            }
        }
        names.sort();
        Ok(names)
    }
}

/// The storage the core's store works on: the handles and bytes of the
/// names [`Opfs::prepare`] prepared.
pub(crate) struct OpfsStorage(Opfs);

impl Storage for OpfsStorage {
    fn size(&self, name: &str) -> io::Result<Option<u64>> {
        let shared = self.0.state();
        let state = shared.borrow();
        let entry = state.entry(name)?;
        if let Some(bytes) = &entry.created {
            return Ok(Some(bytes.len() as u64));
        }
        if let Some(len) = entry.moved {
            return Ok(Some(len));
        }
        match &entry.file {
            Some((_, handle)) => Ok(Some(handle.get_size().map_err(js_error)? as u64)),
            None => Ok(None),
        }
    }

    fn read(&self, name: &str, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let shared = self.0.state();
        let state = shared.borrow();
        let entry = state.entry(name)?;
        if let Some(bytes) = &entry.created {
            let start = (offset as usize).min(bytes.len());
            let read = (bytes.len() - start).min(buf.len());
            buf[..read].copy_from_slice(&bytes[start..start + read]);
            return Ok(read);
        }
        let (_, handle) = entry
            .file
            .as_ref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let at = FileSystemReadWriteOptions::new();
        at.set_at(offset as f64);
        Ok(handle
            .read_with_u8_array_and_options(buf, &at)
            .map_err(js_error)? as usize)
    }

    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let shared = self.0.state();
        let mut state = shared.borrow_mut();
        let entry = state.entry_mut(name)?;
        if let Some((_, handle)) = &entry.file {
            let at = FileSystemReadWriteOptions::new();
            at.set_at(handle.get_size().map_err(js_error)?);
            let written = handle
                .write_with_u8_array_and_options(bytes, &at)
                .map_err(js_error)? as usize;
            if written != bytes.len() {
                return Err(io::Error::from(io::ErrorKind::QuotaExceeded));
            }
            return Ok(());
        }
        entry
            .created
            .get_or_insert_with(Vec::new)
            .extend_from_slice(bytes);
        Ok(())
    }

    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        let shared = self.0.state();
        let mut state = shared.borrow_mut();
        let entry = state.entry_mut(name)?;
        if let Some(bytes) = &mut entry.created {
            bytes.truncate(len as usize);
            return Ok(());
        }
        match &entry.file {
            Some((_, handle)) => handle.truncate_with_f64(len as f64).map_err(js_error),
            None => Err(io::Error::from(io::ErrorKind::NotFound)),
        }
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        let shared = self.0.state();
        let mut state = shared.borrow_mut();
        let id = *state.names.get(from).ok_or_else(|| not_prepared(from))?;
        let entry = state
            .entries
            .get_mut(&id)
            .filter(|entry| entry.exists())
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        // A rename needs the file closed: settling moves it and opens it
        // again under its new name. A file still in memory just takes it.
        let file = match entry.file.take() {
            Some((file, handle)) => {
                entry.moved = Some(handle.get_size().map_err(js_error)? as u64);
                handle.close();
                Some(file)
            }
            None => None,
        };
        // A move onto a name that holds a file replaces it, which is
        // harmless: a stored file's name is the hash of its content.
        if let Some(old) = state.names.remove(to)
            && let Some(entry) = state.entries.remove(&old)
            && let Some((_, handle)) = entry.file
        {
            handle.close();
        }
        state.names.remove(from);
        state.names.insert(to.to_owned(), id);
        // The old name now stands for an absent file.
        state.entry_or_new(from);
        if let Some(file) = file {
            state.ops.push(Op::Rename {
                to: to.to_owned(),
                file,
            });
        }
        Ok(())
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        let shared = self.0.state();
        let mut state = shared.borrow_mut();
        let id = state.entry_or_new(name);
        let file = state.entries.get_mut(&id).and_then(|entry| {
            entry.created = None;
            entry.moved = None;
            entry.file.take().map(|(file, handle)| {
                handle.close();
                file
            })
        });
        state.ops.push(Op::Remove {
            name: name.to_owned(),
            file,
        });
        Ok(())
    }

    fn list(&self) -> io::Result<Vec<String>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            crate::texts::error::OPFS_LISTED_LATER,
        ))
    }
}

/// The error a JavaScript call threw, as an I/O error of its kind: a full
/// quota as `QuotaExceeded`, a file another worker holds as `WouldBlock`.
fn js_error(value: JsValue) -> io::Error {
    let name = value
        .dyn_ref::<DomException>()
        .map(DomException::name)
        .unwrap_or_default();
    let kind = match name.as_str() {
        "QuotaExceededError" => io::ErrorKind::QuotaExceeded,
        "NotFoundError" => io::ErrorKind::NotFound,
        "NoModificationAllowedError" | "InvalidStateError" => io::ErrorKind::WouldBlock,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, crate::texts::error::opfs_failed(name))
}

async fn awaited(promise: js_sys::Promise) -> io::Result<JsValue> {
    JsFuture::from(promise).await.map_err(js_error)
}

/// The origin's OPFS root, from the worker's navigator.
async fn root() -> io::Result<FileSystemDirectoryHandle> {
    let scope: web_sys::WorkerGlobalScope = js_sys::global().unchecked_into();
    let root = awaited(scope.navigator().storage().get_directory()).await?;
    Ok(root.unchecked_into())
}

/// The folder `name` in `parent`, created when `create`; `None` when it is
/// not there.
async fn directory(
    parent: &FileSystemDirectoryHandle,
    name: &str,
    create: bool,
) -> io::Result<Option<FileSystemDirectoryHandle>> {
    let options = FileSystemGetDirectoryOptions::new();
    options.set_create(create);
    match awaited(parent.get_directory_handle_with_options(name, &options)).await {
        Ok(folder) => Ok(Some(folder.unchecked_into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The folder of `name`'s space and its file name.
fn split(name: &str) -> io::Result<(&str, &str)> {
    name.split_once('/').ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            crate::texts::error::opfs_name_without_space(name),
        )
    })
}

/// Opens `name` with a sync access handle, asking again while another
/// worker holds it; `None` when the folder does not hold it.
async fn open_file(
    folder: &FileSystemDirectoryHandle,
    name: &str,
) -> io::Result<Option<(FileSystemFileHandle, FileSystemSyncAccessHandle)>> {
    let (space, file) = split(name)?;
    let Some(space) = directory(folder, space, false).await? else {
        return Ok(None);
    };
    let file = match awaited(space.get_file_handle(file)).await {
        Ok(file) => file.unchecked_into::<FileSystemFileHandle>(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let handle = access(&file).await?;
    Ok(Some((file, handle)))
}

/// A sync access handle on `file`, asked for again on a short backoff
/// while another worker still holds one.
async fn access(file: &FileSystemFileHandle) -> io::Result<FileSystemSyncAccessHandle> {
    let mut pause = FIRST_PAUSE;
    let mut tries = 0;
    loop {
        match awaited(file.create_sync_access_handle()).await {
            Ok(handle) => return Ok(handle.unchecked_into()),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock && tries < RETRIES => {
                tries += 1;
                crate::sync::time::sleep(pause).await;
                pause *= 2;
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                return Err(io::Error::other(crate::texts::error::OPFS_HELD_ELSEWHERE));
            }
            Err(error) => return Err(error),
        }
    }
}

/// Creates `name` with `bytes`, flushed, and opens it.
async fn create_file(
    folder: &FileSystemDirectoryHandle,
    name: &str,
    bytes: &[u8],
) -> io::Result<(FileSystemFileHandle, FileSystemSyncAccessHandle)> {
    let (space, file) = split(name)?;
    let space = directory(folder, space, true)
        .await?
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let options = FileSystemGetFileOptions::new();
    options.set_create(true);
    let file: FileSystemFileHandle = awaited(space.get_file_handle_with_options(file, &options))
        .await?
        .unchecked_into();
    let handle = access(&file).await?;
    let written = handle
        .write_with_u8_array_and_options(bytes, &FileSystemReadWriteOptions::new())
        .map_err(js_error);
    let flushed = written.and_then(|written| match written as usize == bytes.len() {
        true => handle.flush().map_err(js_error),
        false => Err(io::Error::from(io::ErrorKind::QuotaExceeded)),
    });
    if let Err(error) = flushed {
        handle.close();
        let _ = awaited(space.remove_entry(name_of(name))).await;
        return Err(error);
    }
    Ok((file, handle))
}

fn name_of(name: &str) -> &str {
    name.rsplit_once('/').map_or(name, |(_, file)| file)
}

/// Moves the closed `file` to `to`, always naming the folder: WebKit
/// knows `move` only with it.
async fn move_file(
    folder: &FileSystemDirectoryHandle,
    file: &FileSystemFileHandle,
    to: &str,
) -> io::Result<()> {
    let (space, name) = split(to)?;
    let space = directory(folder, space, true)
        .await?
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let moving = js_sys::Reflect::get(file, &"move".into()).map_err(js_error)?;
    let moving: js_sys::Function = moving.dyn_into().map_err(|_| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            crate::texts::error::OPFS_NO_MOVE,
        )
    })?;
    let promise = moving
        .call2(file, &space, &name.into())
        .map_err(js_error)?
        .unchecked_into::<js_sys::Promise>();
    awaited(promise).await.map(|_| ())
}

async fn remove(folder: &FileSystemDirectoryHandle, name: &str) -> io::Result<()> {
    let (space, file) = split(name)?;
    let Some(space) = directory(folder, space, false).await? else {
        return Ok(());
    };
    match awaited(space.remove_entry(file)).await {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The names and kinds of what `folder` holds.
async fn entries(folder: &FileSystemDirectoryHandle) -> io::Result<Vec<(String, String)>> {
    let iterator = folder.entries();
    let mut out = Vec::new();
    loop {
        let next = js_sys::Reflect::get(&iterator, &"next".into()).map_err(js_error)?;
        let next: js_sys::Function = next.unchecked_into();
        let step = awaited(next.call0(&iterator).map_err(js_error)?.unchecked_into()).await?;
        if js_sys::Reflect::get(&step, &"done".into())
            .map_err(js_error)?
            .is_truthy()
        {
            return Ok(out);
        }
        let pair: js_sys::Array = js_sys::Reflect::get(&step, &"value".into())
            .map_err(js_error)?
            .unchecked_into();
        let name = pair.get(0).as_string().unwrap_or_default();
        let kind = js_sys::Reflect::get(&pair.get(1), &"kind".into())
            .map_err(js_error)?
            .as_string()
            .unwrap_or_default();
        out.push((name, kind));
    }
}
