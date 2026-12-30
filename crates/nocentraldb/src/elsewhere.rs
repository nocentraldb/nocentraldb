//! What another handle of the same database committed (NOC-1080). Two
//! handles of one native database, in one process or in two, each keep
//! the logs and each space's membership in memory, from which the member's
//! next change takes its author sequence, heads, clock, generation and
//! key. The view loads its logs again when SQLite says another connection
//! committed ([`View::read_changes_from_elsewhere`]); this reads each
//! space's state again from them, and adds a space the other handle
//! created or joined.
//!
//! Every operation takes the database's state through
//! [`crate::lock::lock`], which looks first, so that a write after the
//! other handle's commit seals under what it committed. The member's next
//! change then takes the write lock ([`crate::next::next`], with
//! [`View::claim`]), and reads once more what was committed before it, so
//! that nothing commits between what the change takes from the logs and
//! the change; the lock goes when the operation lets go of the state
//! ([`release`]).
//!
//! [`View::read_changes_from_elsewhere`]: ncdb_core::view::View::read_changes_from_elsewhere
//! [`View::claim`]: ncdb_core::view::View::claim

use crate::db::{Inner, SpaceState};

/// Reads what another handle committed since the view last looked, when
/// the state is taken. A failure to look leaves the state as it was: the
/// member's next change looks again when it takes the write lock.
pub(crate) fn catch_up(inner: &mut Inner) {
    if inner.view.read_changes_from_elsewhere().is_ok() {
        follow(inner);
    }
}

/// Commits the changes the operation wrote under the write lock its first
/// next change took, when it lets go of the state. When the commit fails,
/// nothing of them is kept, and the state follows the logs back.
pub(crate) fn release(inner: &mut Inner) {
    if inner.view.end_claim().is_err() {
        read_every_space(inner);
        return;
    }
    follow(inner);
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
    for space in spaces {
        match inner.spaces.get_mut(&space) {
            Some(state) => state.read_again(&inner.view, space, inner.member.key()),
            None => {
                let mut state = SpaceState::from_log(&inner.view, space, inner.member.key());
                // As an open restores them; a failure leaves the space
                // without them, as before the other handle's commit.
                let _ = crate::sync::restore_person_keys(&mut inner.view, space, &mut state);
                inner.spaces.insert(space, state);
            }
        }
    }
}
