//! What another handle of the same database committed (NOC-1080). Two
//! handles of one native database, in one process or in two, each keep
//! the logs and each space's membership in memory, from which the member's
//! next change takes its author sequence, heads, clock, generation and
//! key. The view brings its logs up to the file when SQLite says another
//! connection committed ([`View::read_changes_from_elsewhere`]); this
//! reads each space's state again from them, and adds a space the other
//! handle created or joined.
//!
//! Every operation takes the database's state through
//! [`crate::lock::lock`], which looks first, so that a read sees what the
//! other handle committed. A write runs in [`writing`]: it takes the write
//! lock, reads once more what was committed before it, and only then
//! checks, numbers, seals and folds, so that nothing commits between what
//! a change takes from the logs and the change. It commits before it
//! answers: an `Ok` is on disk, and a failed commit is the caller's error.
//! Syncing is woken only once the write is committed.
//!
//! [`View::read_changes_from_elsewhere`]: ncdb_core::view::View::read_changes_from_elsewhere

use std::collections::BTreeMap;

use ncdb_core::ids::SpaceId;
use ncdb_core::keys::PersonKey;
use ncdb_core::view::{Error as ViewError, View};

use crate::db::{Inner, SpaceState};
use crate::error::{Error, storage};

/// Reads what another handle committed since the view last looked, when
/// the state is taken. A failure to look leaves the state as it was: a
/// write looks again when it takes the write lock.
pub(crate) fn catch_up(inner: &mut Inner) {
    if inner.view.read_changes_from_elsewhere().is_ok() {
        follow(inner);
    }
}

/// Opens a batch on the view ([`ncdb_core::view::View::begin_batch`]),
/// which reads what another handle committed before it, and has each
/// space's state follow. Returns whether it opened one; inside a batch
/// already, the outer one holds the lock and read it.
pub(crate) fn begin(inner: &mut Inner) -> Result<bool, ViewError> {
    let opened = inner.view.begin_batch()?;
    if opened {
        follow(inner);
    }
    Ok(opened)
}

/// Runs the write `op` under the write lock and commits it before it
/// answers. It takes the lock, reads what another handle committed and
/// has each space's state follow, so that `op` checks, numbers and seals
/// under what the file holds; then it commits, and a failed commit is the
/// answer. When `op` or the commit fails, nothing of it is kept: the view
/// and each space's state follow the file back, and the person-key
/// records it handed to syncing are taken back. Syncing is woken once the
/// commit is through. Inside a batch already, such as a sync's, `op` joins
/// it, and the outer batch commits by its own rules.
pub(crate) fn writing<T>(
    inner: &mut Inner,
    op: impl FnOnce(&mut Inner) -> Result<T, Error>,
) -> Result<T, Error> {
    if inner.view.in_batch() {
        return op(inner);
    }
    #[cfg(all(test, not(target_arch = "wasm32")))]
    if let Some(at) = hook::take_before_lock() {
        at();
    }
    begin(inner).map_err(storage)?;
    let puts = puts(inner);
    inner.writing = true;
    let result = op(inner);
    inner.writing = false;
    let wake = inner.wake_after_commit.take();
    let drawn = std::mem::take(&mut inner.drawn);
    let result = result.and_then(|answer| commit(inner).map(|()| answer));
    match result {
        Ok(answer) => {
            if wake {
                crate::sync::wake(inner);
            }
            Ok(answer)
        }
        Err(error) => {
            // A view that cannot read its log again fails the next write
            // too; the state follows what it could read.
            let _ = inner.view.roll_back_batch();
            take_back(inner, &puts);
            read_every_space(inner);
            forget_drawn(inner, drawn);
            Err(error)
        }
    }
}

/// Forgets the person keys a write that was not committed drew: their
/// entries are not in the log, and the view opens no field with them.
fn forget_drawn(inner: &mut Inner, drawn: Vec<(SpaceId, [u8; 16])>) {
    let Inner { view, spaces, .. } = inner;
    for (space, id) in drawn {
        if let Some(state) = spaces.get_mut(&space) {
            state.person_keys.remove(&id);
            // A view that cannot open its fields again fails the next
            // write too.
            let _ = crate::personal::refresh(view, space, state);
        }
    }
}

/// Commits the batch [`writing`] opened.
fn commit(inner: &mut Inner) -> Result<(), Error> {
    #[cfg(all(test, not(target_arch = "wasm32")))]
    if hook::fail_commit() {
        return Err(storage(ViewError::Sqlite(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR),
            None,
        ))));
    }
    inner.view.end_batch().map_err(storage)
}

/// How many person-key records syncing holds to put, by space, before a
/// write: a write that fails takes back those it added.
fn puts(inner: &Inner) -> BTreeMap<SpaceId, usize> {
    inner.sync.as_ref().map_or_else(BTreeMap::new, |sync| {
        sync.puts
            .iter()
            .map(|(space, records)| (*space, records.len()))
            .collect()
    })
}

/// Takes back the person-key records a failed write handed to syncing:
/// their entries are not in the log.
fn take_back(inner: &mut Inner, before: &BTreeMap<SpaceId, usize>) {
    if let Some(sync) = inner.sync.as_mut() {
        sync.puts.retain(|space, records| match before.get(space) {
            Some(len) => {
                records.truncate(*len);
                true
            }
            None => false,
        });
    }
}

/// Lets go of the state, when the guard of [`crate::lock::lock`] goes. A
/// batch still open then was left by an operation that ended early or
/// panicked: it is rolled back, never committed, and the state follows
/// the file back.
pub(crate) fn release(inner: &mut Inner) {
    inner.writing = false;
    inner.wake_after_commit.set(false);
    let drawn = std::mem::take(&mut inner.drawn);
    if inner.view.in_batch() {
        let _ = inner.view.roll_back_batch();
        read_every_space(inner);
        forget_drawn(inner, drawn);
    }
}

/// Reads each space's state again from the logs when the view loaded them
/// again since the state last followed them.
fn follow(inner: &mut Inner) {
    let reloads = inner.view.reloads();
    if reloads != inner.reloads_followed {
        read_every_space(inner);
    }
}

/// Reads each space's state again from the view's logs, as an open reads
/// it: a space the state holds keeps its person keys, and a space it does
/// not hold yet is added, with the person keys the device kept.
fn read_every_space(inner: &mut Inner) {
    inner.reloads_followed = inner.view.reloads();
    let spaces: Vec<_> = inner.view.spaces().collect();
    let Inner {
        view,
        spaces: states,
        member,
        ..
    } = inner;
    for space in spaces {
        let state = match states.get_mut(&space) {
            Some(state) => {
                state.read_again(view, space, member.key());
                state
            }
            None => states
                .entry(space)
                .or_insert_with(|| SpaceState::from_log(view, space, member.key())),
        };
        follow_person_keys(view, space, state);
    }
}

/// Has the person keys of `space` follow what another handle committed:
/// the keys of the records the file keeps that the state lacks are taken,
/// when their record passes its checks, and the view opens with those of
/// persons not erased; a key the view opens with whose person a shred
/// erased or destroyed since, it opens with no longer, and a destroyed
/// key it holds no longer. It reads only:
/// the other handle's folds opened and emptied the fields in the tables
/// both handles read, so no field is opened again, and a follow on a read
/// takes no write lock. A record that cannot be read leaves the keys as
/// they were, until the next follow or open.
fn follow_person_keys(view: &mut View, space: SpaceId, state: &mut SpaceState) {
    // A key a final shred destroyed is let go of at once, in memory; its
    // records in the file are the shredding handle's to forget.
    state.drop_shredded();
    if let Ok(records) = view.person_key_records(space) {
        for record in records {
            if !state.person_keys.contains_key(&record.person_key) {
                crate::sync::accept_kept_person_key(state, space, record);
            }
        }
    }
    let resolved = state.checks.resolved();
    let open = |id: &[u8; 16]| {
        resolved
            .person_key(*id)
            .is_none_or(|key| !key.erased() && !key.destroyed())
    };
    let gone: Vec<[u8; 16]> = state
        .opened
        .iter()
        .filter(|id| !open(id))
        .copied()
        .collect();
    let new: Vec<([u8; 16], PersonKey)> = state
        .person_keys
        .iter()
        .filter(|(id, _)| !state.opened.contains(*id) && open(id))
        .map(|(id, key)| (*id, key.clone()))
        .collect();
    for id in gone {
        view.drop_person_key(space, id);
        state.opened.remove(&id);
    }
    for (id, key) in new {
        // Memory only, so it does not fail.
        let _ = view.add_person_key(space, id, key);
        state.opened.insert(id);
    }
}

/// What a test runs just before a write takes the write lock, and a
/// commit it makes fail.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod hook {
    use std::cell::{Cell, RefCell};

    type Hook = Box<dyn FnOnce()>;

    thread_local! {
        static BEFORE_LOCK: RefCell<Option<Hook>> = const { RefCell::new(None) };
        static FAIL_COMMIT: Cell<bool> = const { Cell::new(false) };
    }

    /// Runs `at` once, on this thread, when the next write of this thread
    /// has taken the database's state and is about to take the write lock:
    /// a commit `at` makes through another handle falls between the two.
    pub(crate) fn before_lock(at: impl FnOnce() + 'static) {
        BEFORE_LOCK.with(|hook| *hook.borrow_mut() = Some(Box::new(at)));
    }

    /// Makes the commit of the next write on this thread fail.
    pub(crate) fn fail_next_commit() {
        FAIL_COMMIT.with(|fail| fail.set(true));
    }

    pub(super) fn take_before_lock() -> Option<Hook> {
        BEFORE_LOCK.with(|hook| hook.borrow_mut().take())
    }

    pub(super) fn fail_commit() -> bool {
        FAIL_COMMIT.with(|fail| fail.replace(false))
    }
}
