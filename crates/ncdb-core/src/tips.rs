//! The tips of a space's log (RFC 0002, "The change" and "Dependencies"):
//! what a member's next change in the space takes from the log besides
//! its generation. Those are the heads it depends on, the author sequence
//! it carries and the highest clock its clock observes. A control change
//! names its dependencies among the control changes alone (RFC 0008), so
//! the heads among the folded control changes are kept too.
//!
//! The [`Log`](crate::log::Log) keeps them as it appends changes and sets
//! their states: a change folded, received or checked again, adds to them
//! and one un-folded leaves them, so reading them costs no pass over the
//! log. Only the dependencies and the clock of a sealed change need its
//! payload. A change folded through [`Log::receive`](crate::log::Log) was
//! opened by the checks then, and the log keeps what it read.
//!
//! A change whose state was read back from storage, as when a view is
//! reopened or folded again, is opened once, the first time the tips are
//! read ([`Log::tips`](crate::log::Log::tips)), in one pass over the log
//! that keeps only what the next change takes: the heads it found, the
//! highest clock, and the changes depended on that the pass did not read
//! (NOC-820). Until that pass the tips keep nothing for such a change,
//! only that the pass is due (NOC-837), and after it no node for every
//! change of the log, only for the changes folded since. A change that
//! pass read is un-folded rarely, by a revocation; its dependencies were
//! not kept, so the next read of the tips counts them again.
//!
//! The tips equal what a full recount of the log gives: the heads are the
//! folded changes no other folded change depends on, a change the log
//! holds but did not fold being no head, since a rejected or parked
//! sealed change cannot be read; the next sequence of an author is one
//! more than the highest of its changes the log holds, in any state; and
//! the clock is the highest among the folded sealed changes.

use std::collections::{BTreeMap, BTreeSet};

use crate::change::Header;
use crate::clock::Hlc;
use crate::ids::{ChangeId, MemberId};
use crate::membership::ControlBody;

/// What a sealed change's payload gave the tips when it was opened.
#[derive(Clone, Debug)]
pub(crate) struct Opened {
    pub(crate) dependencies: BTreeSet<ChangeId>,
    pub(crate) clock: Hlc,
}

/// What one pass over a log's folded changes, in log order, found
/// ([`Tips::recount`]).
#[derive(Debug, Default)]
pub(crate) struct Recount {
    /// The folded changes no folded change depends on.
    pub(crate) heads: BTreeSet<ChangeId>,
    /// The changes folded changes depend on that the pass did not read, as
    /// folded before their dependents: changes not folded, not held, held
    /// later in the log, or not opened; with how many depend on each.
    pub(crate) covered: BTreeMap<ChangeId, u32>,
    /// The highest clock among the folded sealed changes it opened.
    pub(crate) floor: Hlc,
    /// The folded sealed changes it could not read or open.
    pub(crate) unread: BTreeSet<ChangeId>,
}

/// The heads among a set of changes: the changes of the set no change of
/// the set depends on. One node per change of the set and per change one
/// of them depends on keeps what the heads need, so a change costs one
/// map entry and its dependencies as a slice (NOC-518).
#[derive(Clone, Debug, Default)]
struct Heads {
    nodes: BTreeMap<ChangeId, Node>,
    heads: BTreeSet<ChangeId>,
}

/// What [`Heads`] keeps of one change, in 32 bytes.
#[derive(Clone, Debug, Default)]
struct Node {
    /// Whether a recount put the change here as a head, without its
    /// dependencies, which that recount already took into account.
    recounted: bool,
    /// The change's dependencies, sorted and without repeats, when the
    /// change is in the set.
    dependencies: Option<Box<[ChangeId]>>,
    /// The change's clock, when `clocked`.
    clock: Hlc,
    /// How many changes of the set depend on it.
    covered: u32,
    /// Whether the change has a clock: a sealed change in the set whose
    /// payload was read.
    clocked: bool,
}

impl Node {
    /// Takes the change's clock, if it has one.
    fn take_clock(&mut self) -> Option<Hlc> {
        std::mem::take(&mut self.clocked).then_some(self.clock)
    }
}

impl Heads {
    /// Whether `id` is in the set with its dependencies, so that taking it
    /// out leaves the set right.
    fn tracks(&self, id: ChangeId) -> bool {
        self.nodes
            .get(&id)
            .is_some_and(|node| node.dependencies.is_some() && !node.recounted)
    }

    /// The set a recount found: `heads`, which no change of the set
    /// depends on, and the changes outside it that changes of the set
    /// depend on, with how many do.
    fn recounted(heads: BTreeSet<ChangeId>, covered: BTreeMap<ChangeId, u32>) -> Heads {
        let mut nodes: BTreeMap<ChangeId, Node> = covered
            .into_iter()
            .map(|(id, covered)| {
                let node = Node {
                    covered,
                    ..Node::default()
                };
                (id, node)
            })
            .collect();
        for id in &heads {
            let node = Node {
                recounted: true,
                dependencies: Some(Box::default()),
                ..Node::default()
            };
            nodes.insert(*id, node);
        }
        Heads { nodes, heads }
    }

    /// Adds `id` to the set, with its dependencies and its clock, and
    /// returns the clock it had in the set before, if any.
    fn insert(
        &mut self,
        id: ChangeId,
        dependencies: BTreeSet<ChangeId>,
        clock: Option<Hlc>,
    ) -> Option<Hlc> {
        let old = self.remove(id);
        for dependency in &dependencies {
            self.nodes.entry(*dependency).or_default().covered += 1;
            self.heads.remove(dependency);
        }
        let node = self.nodes.entry(id).or_default();
        if node.covered == 0 {
            self.heads.insert(id);
        }
        node.dependencies = Some(dependencies.into_iter().collect());
        node.recounted = false;
        node.clocked = clock.is_some();
        node.clock = clock.unwrap_or_default();
        old
    }

    /// Takes `id` out of the set, and returns the clock it had in it, if
    /// any.
    fn remove(&mut self, id: ChangeId) -> Option<Hlc> {
        let node = self.nodes.get_mut(&id)?;
        let dependencies = node.dependencies.take()?;
        let clock = node.take_clock();
        if node.covered == 0 {
            self.nodes.remove(&id);
        }
        self.heads.remove(&id);
        for dependency in dependencies {
            let Some(node) = self.nodes.get_mut(&dependency) else {
                continue;
            };
            node.covered -= 1;
            if node.covered == 0 {
                if node.dependencies.is_some() {
                    self.heads.insert(dependency);
                } else {
                    self.nodes.remove(&dependency);
                }
            }
        }
        clock
    }
}

/// The tips of a space's log: its heads, the heads among its control
/// changes, each author's next sequence and the highest clock.
#[derive(Clone, Debug, Default)]
pub struct Tips {
    /// The highest sequence of each author among the changes the log holds.
    sequences: BTreeMap<MemberId, u64>,
    /// The folded changes whose dependencies are known.
    all: Heads,
    /// The folded control changes.
    controls: Heads,
    /// How many folded sealed changes that were opened carry each clock,
    /// so the highest is known when one leaves; `all` keeps the clock of
    /// each.
    seen: BTreeMap<Hlc, usize>,
    /// The folded sealed changes whose payload was not read yet, from the
    /// last recount on; before it, and while `stale`, the recount due reads
    /// them all, and they are not kept one by one (NOC-837).
    unread: BTreeSet<ChangeId>,
    /// The highest clock among the folded sealed changes the last recount
    /// read, which `seen` does not count one by one.
    floor: Hlc,
    /// Whether `all` holds what a recount found, without the dependencies
    /// of the changes it read.
    recounted: bool,
    /// Whether the next read of the tips counts the log's folded changes
    /// again: a sealed change whose payload was not read was folded before
    /// any recount, or a change the recount read was un-folded since, so
    /// `all` and `floor` no longer equal the log's.
    stale: bool,
}

impl Tips {
    /// The heads among the folded changes, which the member's next change
    /// depends on.
    pub fn heads(&self) -> &BTreeSet<ChangeId> {
        &self.all.heads
    }

    /// The heads among the folded control changes, which the member's next
    /// control change depends on (RFC 0008).
    pub fn control_heads(&self) -> &BTreeSet<ChangeId> {
        &self.controls.heads
    }

    /// The next author sequence of `author`: one more than the highest of
    /// its changes the log holds, in any state.
    pub fn next_sequence(&self, author: MemberId) -> u64 {
        self.sequences
            .get(&author)
            .map_or(1, |sequence| sequence + 1)
    }

    /// The highest clock among the folded sealed changes, which the
    /// member's clock observes before its next change.
    pub fn seen(&self) -> Hlc {
        let counted = self.seen.keys().next_back().copied().unwrap_or_default();
        counted.max(self.floor)
    }

    /// A change was appended to the log.
    pub(crate) fn appended(&mut self, header: &Header) {
        let highest = self.sequences.entry(header.author).or_default();
        *highest = (*highest).max(header.sequence);
    }

    /// A control change of the log was folded. Its header carries its
    /// payload, its control body, which names its dependencies.
    pub(crate) fn folded_control(&mut self, id: ChangeId, header: &Header) {
        let dependencies = ControlBody::decode(&header.payload)
            .map(|body| body.dependencies)
            .unwrap_or_default();
        self.controls.insert(id, dependencies.clone(), None);
        let clock = self.all.insert(id, dependencies, None);
        self.forget_clock(clock);
    }

    /// A sealed change of the log was folded. Its dependencies and clock
    /// come from `opened`, when the checks opened it. Otherwise the next
    /// read of the tips reads it: on its own, kept in `unread` until
    /// [`Tips::read`], when a recount ran and none is due; else in the
    /// recount, which it makes due.
    pub(crate) fn folded_sealed(&mut self, id: ChangeId, opened: Option<Opened>) {
        match opened {
            Some(opened) => self.read(id, opened),
            None if self.recounted && !self.stale => {
                self.unread.insert(id);
            }
            None => self.stale = true,
        }
    }

    /// A folded change of the log is folded no more.
    pub(crate) fn unfolded(&mut self, id: ChangeId) {
        self.controls.remove(id);
        if self.unread.remove(&id) {
            return;
        }
        if self.recounted && !self.all.tracks(id) {
            self.stale = true;
            return;
        }
        let clock = self.all.remove(id);
        self.forget_clock(clock);
    }

    /// The folded sealed changes whose payload was not read yet.
    pub(crate) fn unread(&self) -> &BTreeSet<ChangeId> {
        &self.unread
    }

    /// Whether the next read of the tips counts the log's folded changes
    /// again: a sealed change whose state was read back from storage was
    /// folded before any recount, or a change a recount read was un-folded.
    pub(crate) fn needs_recount(&self) -> bool {
        self.stale
    }

    /// What a pass over the log's folded changes found ([`Recount`]),
    /// which replaces what the tips kept of the folded changes; the
    /// control heads and the sequences stay as they are.
    pub(crate) fn recount(&mut self, recount: Recount) {
        self.all = Heads::recounted(recount.heads, recount.covered);
        self.seen.clear();
        self.floor = recount.floor;
        self.unread = recount.unread;
        self.recounted = true;
        self.stale = false;
    }

    /// What the payload of the folded sealed change `id` gave.
    pub(crate) fn read(&mut self, id: ChangeId, opened: Opened) {
        self.unread.remove(&id);
        let old = self.all.insert(id, opened.dependencies, Some(opened.clock));
        self.forget_clock(old);
        *self.seen.entry(opened.clock).or_default() += 1;
    }

    /// Takes a clock a change no longer carries out of the clocks seen.
    fn forget_clock(&mut self, clock: Option<Hlc>) {
        let Some(clock) = clock else {
            return;
        };
        if let Some(count) = self.seen.get_mut(&clock) {
            *count -= 1;
            if *count == 0 {
                self.seen.remove(&clock);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    // On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
    // this routes #[test] there, so every test runs on both targets (NOC-10).
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen_test::wasm_bindgen_test as test;

    use super::*;

    fn id(n: u32) -> ChangeId {
        let mut bytes = [0; 32];
        bytes[..4].copy_from_slice(&n.to_be_bytes());
        ChangeId(bytes)
    }

    /// Folded sealed changes whose states were read back from storage, as
    /// at an open, wait for the one pass the next read of the tips makes:
    /// the tips keep nothing for each of them until then (NOC-837).
    #[test]
    fn changes_read_back_from_storage_keep_nothing_until_the_tips_are_read() {
        let mut tips = Tips::default();
        for n in 0..1_000 {
            tips.folded_sealed(id(n), None);
        }
        assert!(tips.needs_recount());
        assert!(tips.unread().is_empty());

        tips.unfolded(id(7));
        assert!(tips.needs_recount());
        assert!(tips.unread().is_empty());
    }

    /// The recount due after an open counts the changes the tips did not
    /// keep: its heads and clock are the tips'. A change read back from
    /// storage after that recount is kept and read on its own, with no
    /// recount (NOC-837).
    #[test]
    fn the_recount_counts_what_was_not_kept_and_later_reads_are_kept_again() {
        let mut tips = Tips::default();
        tips.folded_sealed(id(1), None);
        tips.folded_sealed(id(2), None);
        let clock = Hlc::default();
        tips.recount(Recount {
            heads: BTreeSet::from([id(2)]),
            floor: clock,
            ..Recount::default()
        });
        assert!(!tips.needs_recount());
        assert_eq!(tips.heads(), &BTreeSet::from([id(2)]));
        assert_eq!(tips.seen(), clock);

        tips.folded_sealed(id(3), None);
        assert!(!tips.needs_recount());
        assert_eq!(tips.unread(), &BTreeSet::from([id(3)]));
        let opened = Opened {
            dependencies: BTreeSet::from([id(2)]),
            clock,
        };
        tips.read(id(3), opened);
        assert!(tips.unread().is_empty());
        assert_eq!(tips.heads(), &BTreeSet::from([id(3)]));
    }
}
