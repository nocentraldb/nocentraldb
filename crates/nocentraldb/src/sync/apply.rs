//! What syncing changes in the database, under its lock: the spaces it
//! syncs, the relay's epoch, the entries it pulled and the results of a
//! push (RFC 0007, "Island mode"; RFC 0002, "A change the relay
//! refuses after the member folded it").

use std::collections::BTreeMap;

use ncdb_core::change::Change;
use ncdb_core::ids::{ChangeId, SpaceId};
use ncdb_core::log::Appended;
use ncdb_core::view::Error as ViewError;

use super::wire::{self, Entry, Pushed};
use super::{SyncState, again};
use crate::db::{Inner, SpaceState};
use crate::subscribe::{Folded, Origin, touched};

/// The codes after which the same push may succeed later: the relay
/// appended nothing, and the change stays unconfirmed (RFC 0007, "The
/// errors"). Every other code is a refusal of the change.
const TRANSIENT: [&str; 2] = ["unavailable", "rate_limited"];

/// The relay's answer to a finalize that came before its 7 days passed
/// (RFC 0007, "The errors").
pub(super) const TOO_EARLY: &str = "too_early";

fn sync(inner: &mut Inner) -> &mut SyncState {
    inner.sync.as_mut().expect("a database that syncs")
}

/// The spaces the database syncs: those it created and those the relay
/// said it belongs to, except those it may no longer read.
pub(super) fn spaces(inner: &Inner) -> Vec<SpaceId> {
    let sync = inner.sync.as_ref();
    let mut spaces: Vec<SpaceId> = inner
        .spaces
        .keys()
        .copied()
        .filter(|space| sync.is_none_or(|s| !s.stopped.contains(space)))
        .filter(|space| sync.is_none_or(|s| !s.compacted.contains(space)))
        .collect();
    // The account space goes first, so its genesis reaches the relay
    // before any other: on a relay that lets an account it does not list
    // create one space, that space must be the account space (RFC 0007,
    // "Who may create a space"; NOC-287).
    if let Some(account) = crate::account::space(inner) {
        spaces.sort_by_key(|space| *space != account);
    }
    spaces
}

/// Reads back what the database kept of its relay: the relay epoch its
/// relay positions belong to, and each space's cursor, derived from those
/// positions (NOC-145). A database that kept no epoch starts with none,
/// and its first `welcome` forgets every position.
pub(super) fn load(inner: &mut Inner) -> Result<(), ViewError> {
    let epoch = inner.view.relay_epoch()?;
    let mut cursors = BTreeMap::new();
    if epoch.is_some() {
        // One pass over the log for every space (NOC-694); a space with no
        // confirmed change starts at 0.
        let known = inner.view.relay_cursors()?;
        for space in inner.view.spaces() {
            cursors.insert(space, known.get(&space).copied().unwrap_or(0));
        }
    }
    let sync = sync(inner);
    sync.epoch = epoch;
    sync.cursors = cursors;
    Ok(())
}

/// What `welcome` says: the relay's epoch, and the spaces this member
/// belongs to. An epoch other than the one the relay positions belong to
/// makes every relay position unconfirmed and every cursor 0 (RFC 0007,
/// "Restores and the relay epoch"), and is kept with the database, so a
/// reopened database starts from its cursors. A database that knew no
/// epoch yet, such as one kept before NOC-145, forgets its positions too,
/// without reporting a new epoch: pulling from 0 confirms again every
/// change the relay still holds, and the rest is pushed again. A space the
/// database does not hold yet is joined: its changes fold as they arrive,
/// and its keys come with them. The changes the relay refused with
/// `unknown_space` or `not_member`, in a space `welcome` names or, after
/// a new epoch, in any space, are pushed again (NOC-818); those it refused
/// with `unsupported_suite`, in any space, are pushed again on each
/// `welcome`, which may come from an upgraded relay (NOC-844). In a new
/// epoch the member also puts its person-key records again
/// (`person_keys::again`; NOC-841).
pub(super) fn welcome(
    inner: &mut Inner,
    epoch: [u8; 16],
    spaces: &[SpaceId],
) -> Result<(), ViewError> {
    #[cfg(test)]
    {
        sync(inner).welcomes += 1;
    }
    let known = sync(inner).epoch;
    if known != Some(epoch) {
        inner.view.forget_relay_positions()?;
        inner.view.set_relay_epoch(epoch)?;
        let sync = sync(inner);
        sync.cursors.clear();
        sync.heads.clear();
        sync.pulled.clear();
        sync.epoch_changed = known.is_some();
    }
    sync(inner).epoch = Some(epoch);
    for space in spaces {
        if !inner.spaces.contains_key(space) {
            let state = SpaceState::new(*space, inner.member.key());
            inner.spaces.insert(*space, state);
        }
    }
    // A change refused because the space or this member was missing at
    // the relay is pushed again once the relay names the space, or in a
    // new epoch (NOC-818).
    let present: Vec<SpaceId> = match known != Some(epoch) {
        true => inner.spaces.keys().copied().collect(),
        false => spaces.to_vec(),
    };
    for space in present {
        again::present(inner, space)?;
    }
    // A change refused because the relay did not know its suite is pushed
    // again on each new connection, which may reach an upgraded relay
    // (NOC-844).
    let held: Vec<SpaceId> = inner.spaces.keys().copied().collect();
    for space in held {
        again::connected(inner, space)?;
        // A genesis the relay did not admit goes up again when the app
        // passed an admission function (NOC-984).
        again::admission(inner, space)?;
    }
    if known != Some(epoch) {
        super::person_keys::again(inner)?;
    }
    Ok(())
}

/// What `added` says: this member was added to `space` while connected
/// (RFC 0007, "Subscribe"). A space the database does not hold yet is
/// joined, as from `welcome`; a space the relay had stopped is synced
/// again, and once no space stays stopped the sync status no longer
/// reports the removal. Returns whether the session must pull, push and
/// subscribe to the space; a space it already follows needs that only
/// when a change of it was refused because the space or this member was
/// missing at the relay, which is pushed again now (NOC-818).
pub(super) fn added(inner: &mut Inner, space: SpaceId) -> Result<bool, ViewError> {
    let joined = !inner.spaces.contains_key(&space);
    if joined {
        let state = SpaceState::new(space, inner.member.key());
        inner.spaces.insert(space, state);
    }
    // Under `FilePolicy::All`, its files are loaded again.
    inner.loads.left_out.remove(&space);
    inner.loads.look.spaces.insert(space);
    let sync = sync(inner);
    let restarted = sync.stopped.remove(&space);
    if sync.stopped.is_empty() {
        sync.removed = None;
    }
    let refused = again::present(inner, space)?;
    Ok(joined || restarted || refused)
}

/// Records the head of `space` the relay told: the highest relay position
/// the member heard of. Once the cursor reaches it, the space's initial
/// sync is complete (RFC 0009, "Sync and status").
pub(super) fn heard(inner: &mut Inner, space: SpaceId, head: u64) {
    let cursor = cursor(inner, space);
    let sync = sync(inner);
    let known = sync.heads.entry(space).or_insert(0);
    *known = (*known).max(head);
    if cursor >= *known {
        sync.pulled.insert(space);
    }
}

/// The cursor of `space`.
pub(super) fn cursor(inner: &Inner, space: SpaceId) -> u64 {
    let sync = inner.sync.as_ref().expect("a database that syncs");
    sync.cursors.get(&space).copied().unwrap_or(0)
}

/// Folds entries of `space` in position order, from its cursor on, and
/// records each one's relay position, all in one commit: a commit per
/// change waited for the disk twice per change, which made a catch-up in
/// the browser take 38 s for 5,000 changes (NOC-755). Returns whether the
/// entries left a gap after the cursor, so that the member pulls the
/// missing range.
pub(super) fn entries(
    inner: &mut Inner,
    space: SpaceId,
    entries: Vec<Entry>,
) -> Result<bool, ViewError> {
    let mut cursor = cursor(inner, space);
    let mut folded = false;
    let mut gap = false;
    // What other folds of the space touched before is not sync's.
    inner.view.take_touched(space);
    crate::elsewhere::begin(inner)?;
    let result = (|| -> Result<(), ViewError> {
        for entry in entries {
            if entry.position <= cursor {
                continue;
            }
            if entry.position != cursor + 1 {
                gap = true;
                break;
            }
            folded |= fold(inner, space, &entry.frame)?;
            if let Ok(change) = Change::decode(&entry.frame) {
                inner.view.confirm(space, change.id(), entry.position)?;
            }
            cursor = entry.position;
        }
        Ok(())
    })();
    if let Err(error) = result.and_then(|()| inner.view.end_batch()) {
        failed_page(inner, space);
        return Err(error);
    }
    sync(inner).cursors.insert(space, cursor);
    if folded {
        folded_remote(inner, space);
    }
    Ok(gap)
}

/// After a page, control changes or a push answer of `space` that were
/// not stored: the batch rolls back, and what its folds taught the
/// space's state in memory is read again from the log, so the checks hold
/// no membership, key or control change the log does not, and sync keeps
/// the refusals the log holds. The person keys held in memory stay, as
/// their records do; the cursor stays, so the member pulls a page again,
/// and the changes of a push answer stay unconfirmed, so it pushes them
/// again.
fn failed_page(inner: &mut Inner, space: SpaceId) {
    // A view that cannot read its log again fails the next fold too.
    let _ = inner.view.roll_back_batch();
    let member = inner.member.key();
    if let Some(state) = inner.spaces.get_mut(&space) {
        state.read_again(&inner.view, space, member);
    }
    again::reload(inner, space);
}

/// Folds the control change that removed this member from `space`, which
/// the relay's error carried (RFC 0007, "The errors"), and records its
/// relay position. The cursor stays where it is: the member holds no entry
/// between it and the removal, and never pulls the space again unless it
/// is added again. Its own changes above the cutoff become rejected, as on
/// every other copy (RFC 0008, "A member removed while offline who keeps
/// writing").
pub(super) fn removal(inner: &mut Inner, space: SpaceId, removal: Entry) -> Result<(), ViewError> {
    controls(inner, space, vec![removal])
}

/// Whether the member joins `space`: it holds no space key that opens the
/// space's genesis, so it reads the space's control changes through `keys`
/// before it pulls (RFC 0006, "A space being joined").
pub(super) fn joining(inner: &Inner, space: SpaceId) -> bool {
    inner
        .spaces
        .get(&space)
        .is_none_or(|state| state.checks.model_id().is_none())
}

/// Folds control changes of `space` that the relay served out of the
/// log's order, as `keys` or an error gives them, and records each one's
/// relay position, all in one commit. The cursor stays where it is: the
/// pull brings them again, and the member recognises them by their ids
/// (RFC 0002, "The cursor"). When they are not stored, nothing of them is
/// kept, and the space's state is read again from the log (NOC-813).
pub(super) fn controls(
    inner: &mut Inner,
    space: SpaceId,
    entries: Vec<Entry>,
) -> Result<(), ViewError> {
    inner.view.take_touched(space);
    let mut folded = false;
    crate::elsewhere::begin(inner)?;
    let result = (|| -> Result<(), ViewError> {
        for entry in entries {
            folded |= fold(inner, space, &entry.frame)?;
            if let Ok(change) = Change::decode(&entry.frame) {
                inner.view.confirm(space, change.id(), entry.position)?;
            }
        }
        Ok(())
    })();
    if let Err(error) = result.and_then(|()| inner.view.end_batch()) {
        failed_page(inner, space);
        return Err(error);
    }
    if folded {
        folded_remote(inner, space);
    }
    Ok(())
}

/// Folds one frame of `space` that the relay served. Returns whether it
/// was new to the log.
fn fold(inner: &mut Inner, space: SpaceId, frame: &[u8]) -> Result<bool, ViewError> {
    let Inner {
        view,
        spaces,
        member,
        ..
    } = &mut *inner;
    let state = spaces
        .entry(space)
        .or_insert_with(|| SpaceState::new(space, member.key()));
    match view.receive(frame, &mut state.checks) {
        Ok(Appended::New(_)) => {
            state.forget_shredded(view, space)?;
            crate::personal::refresh(view, space, state)?;
            crate::status::note_shreds(view, space, state.checks.resolved())?;
            sync(inner).folds += 1;
            if again::check(inner, space)? {
                sync(inner).wake.send_replace(());
            }
            Ok(true)
        }
        Ok(Appended::Duplicate(_)) | Err(ViewError::Receive(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

/// What follows a fold of changes the relay served: acknowledgements, the
/// watchers of the touched objects, and the device's account records.
fn folded_remote(inner: &mut Inner, space: SpaceId) {
    // The acknowledgements are written again by the next fold if this
    // fails, since the log then holds none of them.
    let _ = super::acknowledge::acknowledge(inner, space);
    let collections = inner.model.collections.keys().cloned().collect();
    let objects = inner.view.take_touched(space);
    touched(
        &mut inner.watchers,
        &Folded {
            space,
            collections: &collections,
            touched: &objects,
            origin: Origin::Remote,
        },
    );
    crate::subscribe::touched_elsewhere(
        &mut inner.watchers,
        &mut inner.view,
        space,
        Origin::Remote,
    );
    // What the fold changed of the device's spaces or roles, or the
    // account space it now holds, reaches its records there (RFC
    // 0010, "The account space"). A failed write is made again by the
    // next fold, so it does not stop this one.
    let _ = crate::account::reconcile(inner);
}

/// Records the results of a push of the changes `ids` of `space`, all in
/// one commit: a confirmation in a commit of its own waited for the disk
/// once per change, which capped how fast a device confirms a large push
/// (NOC-823). When they are not stored, none of them is kept, and the
/// changes stay unconfirmed, so the member pushes them again and the relay
/// answers them as duplicates. A refusal is recorded by the code
/// [`wire::mapped_code`] maps it to, as the sync status shows it, so the
/// relay's own text never reaches the log (NOC-188). Returns the transient
/// code that stopped it, after which the rest stays unconfirmed; the
/// results before it are kept. A `too_early`, the relay's answer to a
/// finalize that came before its 7 days passed, is no refusal: the
/// finalize, and every change after it, stay unconfirmed, since those
/// after it may rest on it and the relay would refuse them; the space is
/// pushed again later (RFC 0007, "The errors"; pm, NOC-234). It is
/// returned like a transient code, but it ends only this space's push.
pub(super) fn pushed(
    inner: &mut Inner,
    space: SpaceId,
    ids: &[ChangeId],
    results: Vec<Pushed>,
) -> Result<Option<String>, ViewError> {
    let opened = crate::elsewhere::begin(inner)?;
    let result = record_pushed(inner, space, ids, results);
    if !opened {
        return result;
    }
    match result.and_then(|stopped| inner.view.end_batch().map(|()| stopped)) {
        Ok(stopped) => Ok(stopped),
        Err(error) => {
            failed_page(inner, space);
            Err(error)
        }
    }
}

/// Records `reason` as the refusal of the genesis `id` of `space`, which
/// the relay refused with `not_allowed` and whose admission failed
/// (`session::admission`; NOC-984).
pub(super) fn not_admitted(
    inner: &mut Inner,
    space: SpaceId,
    id: ChangeId,
    reason: &str,
) -> Result<(), ViewError> {
    inner.view.refuse(space, id, reason)
}

/// Records the results [`pushed`] stores in one commit.
fn record_pushed(
    inner: &mut Inner,
    space: SpaceId,
    ids: &[ChangeId],
    results: Vec<Pushed>,
) -> Result<Option<String>, ViewError> {
    for (id, result) in ids.iter().zip(results) {
        match result {
            Pushed::Accepted(position) | Pushed::Duplicate(position) => {
                inner.view.confirm(space, *id, position)?;
            }
            Pushed::Rejected(code) => {
                let code = wire::mapped_code(&code);
                if TRANSIENT.contains(&code.as_str()) {
                    return Ok(Some(code));
                }
                if code == TOO_EARLY {
                    let sync = sync(inner);
                    let at = super::time::Instant::now() + sync.too_early_retry;
                    sync.retries.entry(space).or_insert(at);
                    return Ok(Some(code));
                }
                inner.view.refuse(space, *id, &code)?;
                again::refused(inner, space, *id);
            }
        }
    }
    Ok(None)
}

/// Stops syncing `space`: the relay said, with `code`, that this member
/// may not read it. The member keeps its copy (RFC 0007, `removed_member`),
/// and the sync status reports the code. A space that was not stopped
/// before has its unconfirmed changes pushed once more ([`flushing`]).
pub(super) fn stop(inner: &mut Inner, space: SpaceId, code: String) {
    let sync = sync(inner);
    if sync.stopped.insert(space) {
        sync.flush.insert(space);
    }
    sync.live.remove(&space);
    sync.removed = Some(code);
}

/// The code of a relay that moved a range of a space into the archive
/// (RFC 0007, "The errors").
pub(super) const COMPACTED: &str = "compacted";

/// Stops syncing `space` until the database is opened again: the relay
/// answered `compacted`, and this SDK cannot fetch the archive. The cursor
/// stays, its unconfirmed changes stay unconfirmed, and the sync status
/// reports the code (NOC-630).
pub(super) fn compacted(inner: &mut Inner, space: SpaceId) {
    let sync = sync(inner);
    sync.compacted.insert(space);
    sync.live.remove(&space);
}

/// The stopped spaces whose unconfirmed changes wait to be pushed once
/// more: a change the relay appended though its answer was lost, as a
/// leave can be, is confirmed then as a duplicate, and the others are
/// refused, so none waits for a confirmation that cannot come (NOC-276).
pub(super) fn flushing(inner: &Inner) -> Vec<SpaceId> {
    inner
        .sync
        .as_ref()
        .map(|sync| sync.flush.iter().copied().collect())
        .unwrap_or_default()
}

/// Records that the push of a stopped space's unconfirmed changes is done.
pub(super) fn flushed(inner: &mut Inner, space: SpaceId) {
    sync(inner).flush.remove(&space);
}

/// Records that the subscription to `space` caught up with the relay's
/// head.
pub(super) fn caught_up(inner: &mut Inner, space: SpaceId) {
    sync(inner).live.insert(space);
}

/// This member's changes the relay has not confirmed, and those it
/// refused, across every space the database holds. The view keeps these
/// counts as changes are written, received, confirmed and refused, and
/// reads them back when it opens (NOC-147), so this decodes nothing.
pub(super) fn own_counts(inner: &Inner) -> (u64, u64) {
    let me = inner.member.key().id();
    inner
        .spaces
        .keys()
        .fold((0, 0), |(unconfirmed, refused), space| {
            let counts = inner.view.relay_counts(*space, me);
            (unconfirmed + counts.unconfirmed, refused + counts.refused)
        })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "apply_tests.rs"]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "controls_tests.rs"]
pub(crate) mod controls_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "pushed_tests.rs"]
mod pushed_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "present_tests.rs"]
mod present_tests;
