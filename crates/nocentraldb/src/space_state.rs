//! What the database keeps of one space besides its log (`crate::db`):
//! the checks, the member's clock and the person keys it holds.

use std::collections::{BTreeMap, BTreeSet};

use ncdb_core::checks::SealChecks;
use ncdb_core::clock::Clock;
use ncdb_core::ids::SpaceId as CoreSpaceId;
use ncdb_core::keys::{MemberKey, PersonKey};
use ncdb_core::log::State;
use ncdb_core::view::View;

/// What the database keeps of one space besides its log: the checks,
/// which hold the space keys its envelopes gave the member, and the
/// member's clock in the space. The rest of what a write needs comes from
/// the log (`crate::next`).
pub(crate) struct SpaceState {
    pub(crate) checks: SealChecks,
    pub(crate) clock: Clock,
    /// The person keys of the space the member holds, by person-key id,
    /// each from a record whose signature, wrap and commitment held
    /// (`crate::sync::person_keys`). The device keeps their records, so a
    /// reopened database holds them again (NOC-547).
    pub(crate) person_keys: BTreeMap<[u8; 16], PersonKey>,
    /// Whether the relay's records of the space were fetched in the
    /// current connection. Read by the session.
    pub(crate) person_keys_fetched: bool,
    /// The account keys of the writers whose records failed their checks
    /// in the last fetch, though they signed them
    /// (`crate::sync::person_keys`). In memory only, as the person keys.
    pub(crate) bad_person_key_records: BTreeSet<[u8; 32]>,
    /// The ids of the person keys the view opens the space's personal
    /// fields with (`crate::personal::refresh`). In memory only.
    pub(crate) opened: BTreeSet<[u8; 16]>,
}

impl SpaceState {
    /// Drops every person key the space's state names as destroyed: a
    /// shred is final when accepted, and a provisional one once an accepted
    /// erasure decision finalizes it, so the member destroys its copy then
    /// (RFC 0008, "A shred is final when accepted"). A provisional shred
    /// alone keeps the key. A destroyed key is never held again, since its
    /// records are not accepted (`crate::sync::person_keys`).
    ///
    /// Gives the ids of the keys it dropped, whose kept records go with
    /// them ([`SpaceState::forget_shredded`]).
    pub(crate) fn drop_shredded(&mut self) -> Vec<[u8; 16]> {
        let resolved = self.checks.resolved();
        let destroyed: Vec<[u8; 16]> = self
            .person_keys
            .keys()
            .filter(|id| resolved.person_key(**id).is_some_and(|key| key.destroyed()))
            .copied()
            .collect();
        for id in &destroyed {
            self.person_keys.remove(id);
        }
        destroyed
    }

    /// Drops every person key the space's state names as destroyed, as
    /// [`SpaceState::drop_shredded`] does, and forgets the records of
    /// `space` the device kept of them (NOC-547).
    pub(crate) fn forget_shredded(
        &mut self,
        view: &mut View,
        space: CoreSpaceId,
    ) -> Result<(), ncdb_core::view::Error> {
        for id in self.drop_shredded() {
            view.forget_person_key_records(space, id)?;
        }
        Ok(())
    }

    /// A space the database holds no change of yet.
    pub(crate) fn new(space: CoreSpaceId, member: MemberKey) -> SpaceState {
        SpaceState {
            checks: SealChecks::new(space, member),
            clock: Clock::new(),
            person_keys: BTreeMap::new(),
            person_keys_fetched: false,
            bad_person_key_records: BTreeSet::new(),
            opened: BTreeSet::new(),
        }
    }

    /// A space whose log `view` holds, as a reopened database finds it:
    /// its checks learn every folded control change of the log, and with
    /// them the membership and the space keys the envelopes give the
    /// member, all at once, so the checks resolve them once (NOC-438). The
    /// clock observes the log on the next write (`crate::next`).
    pub(crate) fn from_log(view: &View, space: CoreSpaceId, member: MemberKey) -> SpaceState {
        let mut state = SpaceState::new(space, member);
        if let Some(log) = view.log(space) {
            let controls = log
                .controls()
                .filter(|(_, state)| matches!(state, Some(State::Folded { .. })))
                .map(|(change, _)| change);
            state.checks.add_controls(controls);
        }
        state
    }

    /// Reads the state again from the log of `space` after a store that
    /// failed in SQLite, so the checks hold what the log holds (NOC-813).
    /// The person keys held in memory stay, as their records do, and so do
    /// the writers whose records failed, and the keys the view opens with,
    /// which reading the log again does not change.
    pub(crate) fn read_again(&mut self, view: &View, space: CoreSpaceId, member: MemberKey) {
        let held = std::mem::take(&mut self.person_keys);
        let bad = std::mem::take(&mut self.bad_person_key_records);
        let opened = std::mem::take(&mut self.opened);
        *self = SpaceState::from_log(view, space, member);
        self.person_keys = held;
        self.bad_person_key_records = bad;
        self.opened = opened;
    }
}
