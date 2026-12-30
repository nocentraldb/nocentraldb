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
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::rc::Rc;

use ncdb_core::file_store::layout;
mod folder;
mod storage;

use folder::*;
use storage::Op;
pub(crate) use storage::OpfsStorage;

use web_sys::{FileSystemDirectoryHandle, FileSystemFileHandle, FileSystemSyncAccessHandle};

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
    /// What the calls recorded that they have not settled yet, in order.
    ops: Vec<Op>,
    /// Taken by each settling, so that calls settle one at a time.
    settling: Rc<tokio::sync::Mutex<()>>,
    /// For each lease, the first failure of a move or remove of a file it
    /// holds that another call settled; its own settling reports it.
    missed: BTreeMap<u64, (io::ErrorKind, String)>,
}

/// A file as the calls see it.
#[derive(Default)]
struct Entry {
    /// The file on OPFS and its open handle, while the folder holds it.
    file: Option<(FileSystemFileHandle, FileSystemSyncAccessHandle)>,
    /// The bytes of a file a call created, until settling writes them.
    created: Option<Rc<Vec<u8>>>,
    /// The size of a file a call renamed, closed until settling moves it
    /// and opens it under its new name.
    moved: Option<u64>,
    /// The leases that hold it.
    holders: BTreeSet<u64>,
}

impl Entry {
    fn exists(&self) -> bool {
        self.file.is_some() || self.created.is_some() || self.moved.is_some()
    }
}

/// Keeps the handles of the names it was prepared for open until it is
/// dropped.
pub(crate) struct Lease {
    opfs: Opfs,
    id: u64,
    entries: Vec<u64>,
}

impl Lease {
    /// Holds what `other` holds as well, for as long as this lives.
    pub(crate) fn join(&mut self, mut other: Lease) {
        let shared = self.opfs.state();
        let mut state = shared.borrow_mut();
        for id in &other.entries {
            if let Some(entry) = state.entries.get_mut(id) {
                entry.holders.remove(&other.id);
                entry.holders.insert(self.id);
            }
        }
        if let Some(missed) = state.missed.remove(&other.id) {
            state.missed.entry(self.id).or_insert(missed);
        }
        self.entries.append(&mut other.entries);
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let shared = self.opfs.state();
        let mut state = shared.borrow_mut();
        for id in std::mem::take(&mut self.entries) {
            if let Some(entry) = state.entries.get_mut(&id) {
                entry.holders.remove(&self.id);
            }
        }
        state.missed.remove(&self.id);
        state.release();
    }
}

impl State {
    /// Closes and forgets each entry no lease holds and no settling needs.
    fn release(&mut self) {
        let pending: BTreeSet<u64> = self.ops.iter().flat_map(Op::pins).collect();
        let idle: Vec<u64> = self
            .entries
            .iter()
            .filter(|(id, entry)| {
                entry.holders.is_empty()
                    && entry.created.is_none()
                    && entry.moved.is_none()
                    && !pending.contains(id)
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

    /// The name the entry `id` has now.
    fn name_of(&self, id: u64) -> Option<String> {
        self.names
            .iter()
            .find(|(_, entry)| **entry == id)
            .map(|(name, _)| name.clone())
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
            settling: Rc::new(tokio::sync::Mutex::new(())),
            missed: BTreeMap::new(),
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

    /// Whether the store was given up.
    fn is_closed(&self) -> bool {
        self.state().borrow().closed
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
        let opened = create_file(&folder, name, &[], &|| self.is_closed()).await?;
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
            return Err(given_up_error());
        }
        let mut lease = Lease {
            opfs: self.clone(),
            id: {
                let shared = self.state();
                let mut state = shared.borrow_mut();
                state.next += 1;
                state.next
            },
            entries: Vec::new(),
        };
        for name in names {
            let known = self.state().borrow().names.get(name).copied();
            // An open from OPFS takes the settling's turn: a move fails on a
            // file whose handle is being opened, as the tidying opens every
            // name it listed beside a download that settles.
            let turns = self.state().borrow().settling.clone();
            let turn = match known {
                Some(_) => None,
                None => Some(turns.lock().await),
            };
            let known = self.state().borrow().names.get(name).copied();
            let id = match known {
                Some(id) => id,
                None => {
                    let folder = self.folder().await?;
                    let file = open_file(&folder, name, &|| self.is_closed()).await?;
                    // Another call may have prepared it meanwhile, or the
                    // database was given up.
                    let shared = self.state();
                    let mut state = shared.borrow_mut();
                    if state.closed {
                        if let Some((_, handle)) = file {
                            handle.close();
                        }
                        return Err(given_up_error());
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
                entry.holders.insert(lease.id);
            }
            drop(turn);
            lease.entries.push(id);
        }
        Ok(lease)
    }

    /// Does what the call that holds `lease` recorded: its renames and
    /// removes in order, then writes each file it created and opens it. A
    /// file that cannot be written fails it, with `storageFull`'s kind when
    /// the quota is full. Calls settle one at a time, and each settles only
    /// the records of the files its lease holds, so that each learns the
    /// outcome of its own and none answers before its own moves are done.
    pub(crate) async fn settle(&self, lease: &Lease) -> io::Result<()> {
        let turns = self.state().borrow().settling.clone();
        let _turn = turns.lock().await;
        // Before any record is taken: a folder not found leaves them all
        // to a later settling.
        let folder = self.folder().await?;
        let mine: BTreeSet<u64> = lease.entries.iter().copied().collect();
        // This call's files, and those no lease holds any longer: a call
        // cut off before it settled leaves them to the next one.
        let ours: BTreeSet<u64> = {
            let shared = self.state();
            let state = shared.borrow();
            let mut ours = mine.clone();
            ours.extend(
                state
                    .entries
                    .iter()
                    .filter(|(_, entry)| entry.holders.is_empty())
                    .map(|(id, _)| *id),
            );
            ours.extend(state.ops.iter().map(Op::entry).filter(|id| {
                state
                    .entries
                    .get(id)
                    .is_none_or(|entry| entry.holders.is_empty())
            }));
            ours
        };
        // Each op stays recorded until its step has ended, so that a
        // settling dropped midway, as an app may drop a call's future,
        // leaves the rest to the next one; so do the bytes of a new file
        // until they are written, and a moved file not yet opened again.
        let (ops, created, moved) = {
            let shared = self.state();
            let state = shared.borrow();
            let ops: Vec<Op> = state
                .ops
                .iter()
                .filter(|op| ours.contains(&op.entry()))
                .cloned()
                .collect();
            let pending: BTreeSet<u64> = state.ops.iter().map(Op::entry).collect();
            let has = |f: &dyn Fn(&Entry) -> bool| -> Vec<u64> {
                ours.iter()
                    .copied()
                    .filter(|id| state.entries.get(id).is_some_and(f))
                    .collect()
            };
            let created = !has(&|entry| entry.created.is_some()).is_empty();
            let moved: Vec<u64> = has(&|entry| entry.moved.is_some())
                .into_iter()
                .filter(|id| !pending.contains(id))
                .collect();
            (ops, created, moved)
        };
        let result = match ops.is_empty() && !created && moved.is_empty() {
            true => Ok(()),
            false => {
                self.settle_own(&folder, ops, moved, &ours, &mine, lease.id)
                    .await
            }
        };
        let shared = self.state();
        let mut state = shared.borrow_mut();
        let missed = state.missed.remove(&lease.id);
        state.release();
        match (result, missed) {
            (Err(error), _) => Err(error),
            (Ok(()), Some((kind, message))) => Err(io::Error::new(kind, message)),
            (Ok(()), None) => Ok(()),
        }
    }

    /// Settles `ops`, the records of the files `ours` names, and opens the
    /// files `moved` again, for the lease `settler`, which holds `mine`.
    /// It reports only a failure on a file of `mine`; one on a file other
    /// leases hold is theirs, and one on a file a cut-off call left goes
    /// to no call.
    async fn settle_own(
        &self,
        folder: &FileSystemDirectoryHandle,
        ops: Vec<Op>,
        mut renamed: Vec<u64>,
        ours: &BTreeSet<u64>,
        mine: &BTreeSet<u64>,
        settler: u64,
    ) -> io::Result<()> {
        let mut failed = None;
        for op in ops {
            // A tab that gave its database up changes no more files: the
            // step that runs may end, as a crash there would leave it, and
            // none after it starts.
            if self.is_closed() {
                return Err(given_up_error());
            }
            let (id, pins, seq) = (op.entry(), op.pins(), op.seq());
            let done = match op {
                Op::Rename {
                    entry, to, file, ..
                } => {
                    renamed.push(entry);
                    move_file(folder, &file, &to).await
                }
                Op::Remove { name, file, .. } => match file {
                    Some(_) => remove(folder, &name).await,
                    None => Ok(()),
                },
            };
            let shared = self.state();
            let mut state = shared.borrow_mut();
            state.ops.retain(|op| op.seq() != seq);
            if let Err(error) = done {
                // The file still lies under its old name: the next call
                // that prepares that name finds it there.
                let old = *pins.last().unwrap_or(&id);
                state.names.retain(|_, entry| *entry != old);
                let holders = state
                    .entries
                    .get(&id)
                    .map(|entry| entry.holders.clone())
                    .unwrap_or_default();
                for holder in holders.into_iter().filter(|holder| *holder != settler) {
                    state
                        .missed
                        .entry(holder)
                        .or_insert_with(|| (error.kind(), error.to_string()));
                }
                if mine.contains(&id) {
                    failed.get_or_insert(error);
                }
            }
        }
        // The files this call renamed, opened again under their new names
        // for the leases that hold them.
        for id in renamed {
            let held = {
                let shared = self.state();
                let state = shared.borrow();
                let held = state
                    .entries
                    .get(&id)
                    .is_some_and(|entry| !entry.holders.is_empty());
                match state.closed || !held {
                    true => None,
                    false => state.name_of(id),
                }
            };
            let file = match held {
                Some(name) => match open_file(folder, &name, &|| self.is_closed()).await {
                    Ok(file) => file,
                    Err(error) => {
                        if mine.contains(&id) {
                            failed.get_or_insert(error);
                        }
                        None
                    }
                },
                None => None,
            };
            let shared = self.state();
            let mut state = shared.borrow_mut();
            let entry = match state.closed {
                true => None,
                false => state.entries.get_mut(&id),
            };
            match entry {
                Some(entry) => {
                    entry.moved = None;
                    entry.file = file;
                }
                // Given up meanwhile: nothing may keep a handle open.
                None => {
                    if let Some((_, handle)) = file {
                        handle.close();
                    }
                }
            }
        }
        // The files this call created, under the names they have now.
        let created: Vec<(u64, String, Rc<Vec<u8>>)> = {
            let shared = self.state();
            let state = shared.borrow();
            let mut created = Vec::new();
            for id in ours {
                // The name is looked for only for a file created in memory.
                if state.entries.get(id).is_none_or(|e| e.created.is_none()) {
                    continue;
                }
                let Some(name) = state.name_of(*id) else {
                    continue;
                };
                if let Some(bytes) = state.entries.get(id).and_then(|e| e.created.clone()) {
                    created.push((*id, name, bytes));
                }
            }
            created
        };
        for (created_id, name, bytes) in created {
            if self.is_closed() {
                return Err(given_up_error());
            }
            match create_file(folder, &name, &bytes, &|| self.is_closed()).await {
                Ok(opened) => {
                    let shared = self.state();
                    let mut state = shared.borrow_mut();
                    if let Some(entry) = state.entries.get_mut(&created_id) {
                        entry.created = None;
                    }
                    match state.closed {
                        true => opened.1.close(),
                        false => {
                            let id = state.entry_or_new(&name);
                            match state.entries.get_mut(&id) {
                                Some(entry) => entry.file = Some(opened),
                                None => opened.1.close(),
                            }
                        }
                    }
                }
                Err(error) => {
                    // The add failed, so its file is gone: no later
                    // settling writes it. A dropped settling, which does
                    // not get here, leaves the bytes to the next one.
                    if let Some(entry) = self.state().borrow_mut().entries.get_mut(&created_id) {
                        entry.created = None;
                    }
                    if mine.contains(&created_id) {
                        failed.get_or_insert(error);
                    }
                }
            }
        }
        match failed {
            Some(error) => Err(error),
            None => Ok(()),
        }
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
