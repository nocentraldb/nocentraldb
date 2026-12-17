//! The unconfirmed changes a push carries, read a push at a time (RFC
//! 0007, "Island mode", step 2; NOC-519). A burst of writes that outpaces
//! the push leaves many changes of a space unconfirmed; the push reads at
//! most [`wire::MAX_PUSH`] of them at once, so the writer's memory does not
//! grow with the burst. Each read groups its changes into the pushes
//! [`wire::batches`] makes of all of them: a page holds back a last push
//! that more changes could still fill, so the pushes are the same as if the
//! push had read every change at once. A space's genesis goes in a push
//! of its own, so its admission does not depend on what else the push
//! holds (NOC-984).

use ncdb_core::ids::{ChangeId, SpaceId};
use ncdb_core::view::Error as ViewError;

use super::{again, wire};
use crate::db::Inner;

/// The pushes of one read of a space's unconfirmed changes.
pub(super) struct Page {
    /// The pushes to send, in local order: the ids of their changes and
    /// their frames.
    pub(super) pushes: Vec<(Vec<ChangeId>, Vec<Vec<u8>>)>,
    /// The local position of the last change the pushes carry, after
    /// which the next read starts.
    pub(super) after: u64,
    /// Whether the push ends with these pushes.
    pub(super) last: bool,
}

/// Where a push of `space` that starts now reads: after the local
/// position `after` and up to `through`.
pub(super) struct Bounds {
    /// Where the push starts: after the changes the relay confirmed or
    /// refused, as far as the view knows, so a push reads only what came
    /// since the last one, not the space's whole log (NOC-819).
    pub(super) after: u64,
    /// The local position of the newest change the log holds. A change
    /// written during the push waits for the next one.
    pub(super) through: u64,
}

/// Where a push of `space` that starts now reads. A refused change the
/// fold newly accepted since, after a control change the member wrote
/// itself, is unconfirmed again first (RFC 0008, "How the relay applies
/// the rules").
pub(super) fn bounds(inner: &mut Inner, space: SpaceId) -> Result<Bounds, ViewError> {
    again::check(inner, space)?;
    Ok(Bounds {
        after: inner.view.unconfirmed_after(space),
        through: inner.view.newest_local_position()?,
    })
}

/// The next pushes of `space`: those of the changes the relay has neither
/// confirmed nor refused, in local order, after the local position `after`
/// and up to `through`, this member's own and those it received from
/// others. It reads at most [`wire::MAX_PUSH`] changes.
pub(super) fn next(
    inner: &mut Inner,
    space: SpaceId,
    after: u64,
    through: u64,
) -> Result<Page, ViewError> {
    let read = inner
        .view
        .unconfirmed_to_push(space, after, through, wire::MAX_PUSH)?;
    let last = read.len() < wire::MAX_PUSH;
    let mut positions = Vec::with_capacity(read.len());
    let mut ids = Vec::with_capacity(read.len());
    let mut frames = Vec::with_capacity(read.len());
    for (position, change) in read {
        positions.push(position);
        ids.push(change.id());
        frames.push(change.bytes().to_vec());
    }
    let genesis = inner
        .spaces
        .get(&space)
        .and_then(|state| state.checks.resolved().genesis());
    let mut batches = pushes(frames, ids.first().copied() == genesis && genesis.is_some());
    // A last push that is not full could take changes of the next read:
    // it waits for that read, unless it is the only one.
    if !last && batches.len() > 1 && batches.last().is_some_and(|b| b.len() < wire::MAX_PUSH) {
        batches.pop();
    }
    let mut ids = ids.into_iter();
    let mut pushes = Vec::with_capacity(batches.len());
    let mut carried = 0;
    for batch in batches {
        carried += batch.len();
        pushes.push((ids.by_ref().take(batch.len()).collect(), batch));
    }
    let after = match carried {
        0 => after,
        n => positions[n - 1],
    };
    Ok(Page {
        pushes,
        after,
        last,
    })
}

/// The pushes of `frames`, as [`wire::batches`] makes them, except that
/// the first frame goes alone when it is the space's genesis.
pub(super) fn pushes(mut frames: Vec<Vec<u8>>, genesis_first: bool) -> Vec<Vec<Vec<u8>>> {
    if !genesis_first || frames.is_empty() {
        return wire::batches(frames);
    }
    let rest = frames.split_off(1);
    let mut pushes = vec![frames];
    pushes.extend(wire::batches(rest));
    pushes
}
