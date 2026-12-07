//! The one pass over a log that gives its tips the folded changes whose
//! states were read back from storage (NOC-820): it opens each folded
//! sealed change once, in log order, and keeps only the heads it finds,
//! the highest clock and the changes depended on that it did not read,
//! so what the tips keep afterwards does not grow with the log.

use std::borrow::Cow;
use std::collections::BTreeSet;

use super::{Frames, Log, Position, State};
use crate::change::Kind;
use crate::ids::ChangeId;
use crate::membership::ControlBody;
use crate::receive::Checks;
use crate::tips::Recount;

impl Log {
    /// Counts the heads and the highest clock of the log's folded changes
    /// in one pass, opening each folded sealed change with `checks`, read
    /// from `frames` when the log released it.
    pub(super) fn recount_tips(&mut self, checks: &impl Checks, frames: &mut impl Frames) {
        let mut recount = Recount::default();
        // The folded changes the pass read: a dependency on one of them,
        // held earlier, is covered at once.
        let read = |log: &Log, id: ChangeId, before: Position, unread: &BTreeSet<ChangeId>| {
            log.position_of(id).is_some_and(|at| at < before)
                && matches!(log.state(id), Some(State::Folded { .. }))
                && !unread.contains(&id)
        };
        for (index, entry) in self.entries.iter().enumerate() {
            if !matches!(entry.state, Some(State::Folded { .. })) {
                continue;
            }
            let position = Position(index as u64 + 1);
            let dependencies = if entry.kind == Kind::CONTROL {
                let Some(control) = entry.held() else {
                    recount.unread.insert(entry.id);
                    continue;
                };
                ControlBody::decode(&control.header().payload)
                    .map(|body| body.dependencies)
                    .unwrap_or_default()
            } else {
                let change = match entry.held() {
                    Some(change) => Cow::Borrowed(change),
                    None => match frames.stored(self.space, entry.id) {
                        Some(change) => Cow::Owned(change),
                        None => {
                            recount.unread.insert(entry.id);
                            continue;
                        }
                    },
                };
                match checks.open_tips(&change) {
                    Ok(payload) => {
                        recount.floor = recount.floor.max(payload.clock);
                        payload.dependencies
                    }
                    Err(_) => {
                        recount.unread.insert(entry.id);
                        continue;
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
        self.tips.recount(recount);
    }
}
