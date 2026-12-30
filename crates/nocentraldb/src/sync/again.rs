//! Pushing again a change the relay refused (RFC 0008, "How the relay
//! applies the rules"; RFC 0002, "A change the relay refuses after the
//! member folded it"; RFC 0007, "The errors"). A member pushes a refused
//! change to the relay again in two cases. Its own fold newly accepts it
//! after a control change arrived: a concurrent change may have made the
//! revocation behind the refusal ineffective. Or the code said nothing
//! against the change, and the relay may take it now: `unknown_space` and
//! `not_member` once the relay names the space or its epoch changes
//! (NOC-818), `unsupported_suite` on each new connection, which may reach
//! an upgraded relay (NOC-844). And a new space's genesis the relay did
//! not admit, while the app passed an admission function, on each new
//! connection, and once it is admitted, the changes the relay refused for
//! want of it (NOC-984).
//!
//! The sync state keeps each refused change and whether the fold has
//! rejected it since the refusal. When a rejected one is folded again, its
//! refusal is cleared, so it is unconfirmed and pushed once more. If the
//! relay refuses it again, the refusal is recorded again, and only another
//! newly accepting fold pushes it: nothing loops. The rejections seen are
//! kept in memory; a database that opens takes those its log holds.

use ncdb_core::ids::{ChangeId, SpaceId};
use ncdb_core::log::State;
use ncdb_core::view::Error as ViewError;

use crate::db::Inner;

/// Whether the member's fold rejects the change `id` of `space`.
fn rejected(inner: &Inner, space: SpaceId, id: ChangeId) -> bool {
    matches!(inner.view.state(space, id), Some(State::Rejected(_)))
}

/// Takes the refused changes of every space the database holds, as the
/// log has them when the database opens. The log in memory knows them,
/// so this reads no row of the log table (NOC-694).
pub(super) fn load(inner: &mut Inner) {
    let spaces: Vec<SpaceId> = inner.spaces.keys().copied().collect();
    for space in spaces {
        let ids: Vec<ChangeId> = match inner.view.log(space) {
            Some(log) => log.refused().collect(),
            None => continue,
        };
        for id in ids {
            refused(inner, space, id);
        }
    }
}

/// Reads the refused changes of `space` again from its log, after a
/// fold that was not stored changed what sync kept of them (NOC-755).
pub(super) fn reload(inner: &mut Inner, space: SpaceId) {
    if let Some(sync) = inner.sync.as_mut() {
        sync.refused.remove(&space);
    }
    let ids: Vec<ChangeId> = match inner.view.log(space) {
        Some(log) => log.refused().collect(),
        None => return,
    };
    for id in ids {
        refused(inner, space, id);
    }
}

/// Keeps the change `id` of `space`, which the relay just refused.
pub(super) fn refused(inner: &mut Inner, space: SpaceId, id: ChangeId) {
    let seen = rejected(inner, space, id);
    if let Some(sync) = inner.sync.as_mut() {
        sync.refused.entry(space).or_default().insert(id, seen);
    }
}

/// Checks the refused changes of `space` after the fold may have changed
/// their state. A rejected one is marked; one folded again after it was
/// rejected loses its refusal, to be pushed once more. Returns whether any
/// did.
pub(super) fn check(inner: &mut Inner, space: SpaceId) -> Result<bool, ViewError> {
    let Some(kept) = inner.sync.as_ref().and_then(|s| s.refused.get(&space)) else {
        return Ok(false);
    };
    let mut seen = Vec::new();
    let mut accepted = Vec::new();
    for (&id, &was_rejected) in kept {
        match inner.view.state(space, id) {
            Some(State::Rejected(_)) if !was_rejected => seen.push(id),
            Some(State::Folded { .. }) if was_rejected => accepted.push(id),
            _ => {}
        }
    }
    for id in &accepted {
        inner.view.clear_refusal(space, *id)?;
    }
    let kept = inner
        .sync
        .as_mut()
        .and_then(|s| s.refused.get_mut(&space))
        .expect("the refused changes of the space");
    for id in seen {
        kept.insert(id, true);
    }
    for id in &accepted {
        kept.remove(id);
    }
    Ok(!accepted.is_empty())
}

/// The codes by which the relay refuses a change because the space, or
/// the member's membership in it, is missing at the relay, not because of
/// the change: what a member meets that pushes a space the relay lost
/// before its creator pushed it again (RFC 0007, "Restores and the relay
/// epoch"; NOC-818).
const ABSENT: [&str; 2] = ["unknown_space", "not_member"];

/// The code by which the relay refuses a change whose suite it does not
/// know: the change waits for an upgraded relay (RFC 0007, "The errors";
/// NOC-87, NOC-866). The relay names no version of its own, so the member
/// pushes such a change again on each new connection, and the first
/// connection to the upgraded relay carries it (NOC-844).
const UNKNOWN_SUITE: [&str; 1] = ["unsupported_suite"];

/// The codes of a genesis the relay did not admit: `not_allowed`, which
/// the relay sends only for a genesis (RFC 0007, "Who may create a
/// space"), and the reasons the session records when its admission failed
/// (`session::admission`).
const NOT_ADMITTED: [&str; 4] = [
    "not_allowed",
    super::session::admission::FAILED,
    super::session::admission::INVALID,
    super::session::admission::REFUSED,
];

/// Forgets, on a new connection, the refusal of the genesis of `space`
/// the relay did not admit, when the app passed an admission function:
/// the genesis goes up again, which fetches an admission again (RFC 0015,
/// "In the SDK"; pm, 2026-12-14, NOC-984). The space's changes after it
/// wait until it is admitted ([`genesis_pushed`]). Once per connection, so
/// a relay that keeps refusing makes no loop. Returns whether any was
/// forgotten.
pub(super) fn admission(inner: &mut Inner, space: SpaceId) -> Result<bool, ViewError> {
    if inner.admission.is_none() {
        return Ok(false);
    }
    let not_admitted = inner.view.log(space).is_some_and(|log| {
        log.refused().any(|id| {
            log.relay_refusal(id)
                .is_some_and(|refusal| NOT_ADMITTED.contains(&refusal.0.as_str()))
        })
    });
    if !not_admitted {
        return Ok(false);
    }
    forget(inner, space, &NOT_ADMITTED)
}

/// Forgets the refusals of `space` whose code is in [`ABSENT`]: the relay
/// holds the space with this member in it again, or its epoch changed.
/// Returns whether any was forgotten.
pub(super) fn present(inner: &mut Inner, space: SpaceId) -> Result<bool, ViewError> {
    forget(inner, space, &ABSENT)
}

/// Forgets the refusals of `space` whose code is in [`UNKNOWN_SUITE`], on
/// a new connection, which may reach an upgraded relay. Returns whether
/// any was forgotten.
pub(super) fn connected(inner: &mut Inner, space: SpaceId) -> Result<bool, ViewError> {
    forget(inner, space, &UNKNOWN_SUITE)
}

/// Forgets the refusals of `space` whose code is in `codes`, all in one
/// commit, so those changes are unconfirmed and pushed once more. The
/// other refusals stay. Returns whether any was forgotten.
fn forget(inner: &mut Inner, space: SpaceId, codes: &[&str]) -> Result<bool, ViewError> {
    let ids: Vec<ChangeId> = match inner.view.log(space) {
        Some(log) => log
            .refused()
            .filter(|id| {
                log.relay_refusal(*id)
                    .is_some_and(|refusal| codes.contains(&refusal.0.as_str()))
            })
            .collect(),
        None => return Ok(false),
    };
    if ids.is_empty() {
        return Ok(false);
    }
    let opened = crate::elsewhere::begin(inner)?;
    let cleared = ids
        .iter()
        .try_for_each(|id| inner.view.clear_refusal(space, *id));
    let stored = match (cleared, opened) {
        (Ok(()), true) => inner.view.end_batch(),
        (Err(error), true) => inner.view.roll_back_batch().and(Err(error)),
        (result, false) => result,
    };
    // Whatever was stored, sync reads the refusals again from the log.
    reload(inner, space);
    stored.map(|()| true)
}

/// What became of a push whose first change is `first`, for the push of
/// the rest of the space.
pub(super) enum Genesis {
    /// `first` is not the space's genesis, or the relay refused it for
    /// another reason, or the app passed no admission function: the push
    /// goes on as before.
    Other,
    /// The relay did not admit the genesis, and the app passed an
    /// admission function: nothing more of the space goes up on this
    /// connection, so a relay that keeps refusing gets only the genesis.
    NotAdmitted,
    /// The relay took the genesis, and the changes it had refused with
    /// `unknown_space` for want of it are unconfirmed again: the push reads
    /// again.
    Admitted,
}

/// What became of the push of `first`, the first change of a push of
/// `space`, once its results are recorded (NOC-984).
pub(super) fn genesis_pushed(
    inner: &mut Inner,
    space: SpaceId,
    first: ChangeId,
) -> Result<Genesis, ViewError> {
    let genesis = inner
        .spaces
        .get(&space)
        .and_then(|state| state.checks.resolved().genesis());
    if genesis != Some(first) || inner.admission.is_none() {
        return Ok(Genesis::Other);
    }
    let refusal = inner
        .view
        .log(space)
        .and_then(|log| log.relay_refusal(first).map(|refusal| refusal.0.clone()));
    Ok(match refusal {
        Some(code) if NOT_ADMITTED.contains(&code.as_str()) => Genesis::NotAdmitted,
        Some(_) => Genesis::Other,
        None if forget(inner, space, &["unknown_space"])? => Genesis::Admitted,
        None => Genesis::Other,
    })
}
