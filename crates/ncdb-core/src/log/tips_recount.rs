//! The one pass over a log that gives its tips the folded changes whose
//! states were read back from storage (NOC-820): it opens each folded
//! sealed change once, in log order, and keeps only the heads it finds,
//! the highest clock and the changes depended on that it did not read,
//! so what the tips keep afterwards does not grow with the log. It reads
//! the frames the log released in one scan of their store, when the store
//! can give them so (NOC-855), and else one by one.

use std::borrow::Cow;
use std::collections::BTreeSet;

use super::{Frames, Log, Position, State};
use crate::change::{Change, Kind};
use crate::ids::ChangeId;
use crate::membership::ControlBody;
use crate::receive::Checks;
use crate::tips::Recount;

impl Log {
    /// Counts the heads and the highest clock of the log's folded changes
    /// in one pass, opening each folded sealed change with `checks`, read
    /// from `frames` when the log released it.
    pub(super) fn recount_tips(&mut self, checks: &impl Checks, frames: &mut impl Frames) {
        let recount = match self.recount_scanned(checks, frames) {
            Some(recount) => recount,
            None => self.recount_one_by_one(checks, frames),
        };
        self.tips.recount(recount);
    }

    /// The pass over one scan of `frames`, which gives the changes of the
    /// space in log order. `None` when the store cannot scan, or its scan
    /// does not give a frame the pass needs before the entries after it:
    /// the pass then reads each frame on its own.
    fn recount_scanned(&self, checks: &impl Checks, frames: &mut impl Frames) -> Option<Recount> {
        let mut recount = Recount::default();
        // The index of the next entry to count, and whether the scan gave
        // every frame needed so far.
        let (mut next, mut whole) = (0, true);
        let scanned = frames.scan(self.space, &mut |id, change| {
            let Some(Position(at)) = self.position_of(id) else {
                return;
            };
            let at = (at - 1) as usize;
            if !whole || at < next {
                return;
            }
            while next < at {
                if self.needs_frame(next) {
                    whole = false;
                    return;
                }
                self.count(&mut recount, next, None, checks);
                next += 1;
            }
            self.count(&mut recount, at, Some(change), checks);
            next = at + 1;
        });
        if !scanned || !whole {
            return None;
        }
        while next < self.entries.len() {
            if self.needs_frame(next) {
                return None;
            }
            self.count(&mut recount, next, None, checks);
            next += 1;
        }
        Some(recount)
    }

    /// The pass reading each frame the log released on its own.
    fn recount_one_by_one(&self, checks: &impl Checks, frames: &mut impl Frames) -> Recount {
        let mut recount = Recount::default();
        for index in 0..self.entries.len() {
            let stored = match self.needs_frame(index) {
                true => frames.stored(self.space, self.entries[index].id),
                false => None,
            };
            self.count(&mut recount, index, stored, checks);
        }
        recount
    }

    /// Whether the entry at `index` is a folded sealed change the log
    /// released, which the pass reads from the store.
    fn needs_frame(&self, index: usize) -> bool {
        let entry = &self.entries[index];
        matches!(entry.state, Some(State::Folded { .. }))
            && entry.kind != Kind::CONTROL
            && entry.held().is_none()
    }

    /// Counts the entry at `index` into `recount`: its change as the log
    /// holds it, or else `stored`, read from the store.
    fn count(
        &self,
        recount: &mut Recount,
        index: usize,
        stored: Option<Change>,
        checks: &impl Checks,
    ) {
        let entry = &self.entries[index];
        if !matches!(entry.state, Some(State::Folded { .. })) {
            return;
        }
        let position = Position(index as u64 + 1);
        // The folded changes the pass read: a dependency on one of them,
        // held earlier, is covered at once.
        let read = |log: &Log, id: ChangeId, before: Position, unread: &BTreeSet<ChangeId>| {
            log.position_of(id).is_some_and(|at| at < before)
                && matches!(log.state(id), Some(State::Folded { .. }))
                && !unread.contains(&id)
        };
        let dependencies = if entry.kind == Kind::CONTROL {
            let Some(control) = entry.held() else {
                recount.unread.insert(entry.id);
                return;
            };
            ControlBody::decode(&control.header().payload)
                .map(|body| body.dependencies)
                .unwrap_or_default()
        } else {
            let change = match (entry.held(), stored) {
                (Some(change), _) => Cow::Borrowed(change),
                (None, Some(change)) => Cow::Owned(change),
                (None, None) => {
                    recount.unread.insert(entry.id);
                    return;
                }
            };
            match checks.open_tips(&change) {
                Ok(payload) => {
                    recount.floor = recount.floor.max(payload.clock);
                    payload.dependencies
                }
                Err(_) => {
                    recount.unread.insert(entry.id);
                    return;
                }
            }
        };
        for dependency in dependencies {
            if read(self, dependency, position, &recount.unread) {
                recount.heads.remove(&dependency);
            } else {
                *recount.covered.entry(dependency).or_default() += 1;
            }
        }
        if recount.covered.remove(&entry.id).is_none() {
            recount.heads.insert(entry.id);
        }
    }
}
