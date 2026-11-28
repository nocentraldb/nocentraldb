//! A control change that gives no key checks no change that waits as "no
//! key" again (NOC-638). A new member receives the whole log before its key
//! envelope, so every sealed change waits as "no key" when its add
//! arrives; checking each of them again on the add verified every signature
//! a second time and gave the same state. Such a change is skipped only
//! when checking it again would give "no key" again: its author is still a
//! member at its generation, and the generation still has no key. So a
//! removal that arrives before the key still rejects its changes above the
//! cutoff as "not a member", and copies that receive the same changes in
//! any order end in the same state (RFC 0002, "Rejected changes").

mod support;

#[path = "support/member.rs"]
mod member;
#[path = "support/space.rs"]
mod space;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use ncdb_core::change::{Change, HeaderFields, Payload};
use ncdb_core::checks::SealChecks;
use ncdb_core::ids::{ChangeId, MemberId, SpaceId};
use ncdb_core::log::{Log, NoFrames, Position, RejectReason, State};
use ncdb_core::membership::Role;
use ncdb_core::receive::{Checks, Stop};
use support::convergence::{self, Config, Mergeable, Op, OpId, Outcome, independent};

use member::{Recorder, set_title};
use space::Space;

const ALICE: u8 = 1;
const BOB: u8 = 2;
const CAROL: u8 = 3;
const DAN: u8 = 4;

/// The changes of the pool the tests name.
struct Pool {
    space: SpaceId,
    changes: Vec<Change>,
    genesis: Change,
    dan: Change,
    carol: Change,
    to_carol: Change,
    alice: [Change; 2],
    dans: [Change; 3],
    removes_dan: Change,
}

/// Alice founds the space with Bob as an admin, Dan as a writer and Carol
/// as a reader. Alice and Dan write under the first generation; Bob rotates
/// to a second, wraps its key to Carol, and Alice and Dan write under it.
/// Alice wraps the first generation's key to Carol, and removes Dan with a
/// cutoff after his first change. Each copy is Carol's.
fn pool() -> &'static Pool {
    static POOL: std::sync::OnceLock<Pool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let mut s = Space::new(ALICE);
        let g = s.genesis.clone();
        let bob = s.add(ALICE, BOB, Role::Admin, &[&g]);
        let dan = s.add(ALICE, DAN, Role::Writer, &[&bob]);
        let carol = s.add(ALICE, CAROL, Role::Reader, &[&dan]);
        let to_carol = s.envelope(ALICE, CAROL, &[&carol]);
        let a1 = s.sealed(ALICE, vec![set_title(1)]);
        let a2 = s.sealed(ALICE, vec![set_title(2)]);
        let d1 = s.sealed(DAN, vec![set_title(3)]);
        let d2 = s.sealed(DAN, vec![set_title(4)]);
        let (rotation, second) = s.rotate(BOB, &[s.first_generation], &[&carol]);
        let to_carol_second = s.envelope_at(BOB, CAROL, second, &[&rotation]);
        let a3 = s.sealed_under(ALICE, second, vec![set_title(5)]);
        let d3 = s.sealed_under(DAN, second, vec![set_title(6)]);
        let removes_dan = s.remove(ALICE, DAN, d1.header().sequence, &[&carol]);
        let changes = vec![
            g.clone(),
            bob,
            dan.clone(),
            carol.clone(),
            to_carol.clone(),
            a1.clone(),
            a2.clone(),
            d1.clone(),
            d2.clone(),
            rotation,
            to_carol_second,
            a3,
            d3.clone(),
            removes_dan.clone(),
        ];
        Pool {
            space: s.space,
            changes,
            genesis: g,
            dan,
            carol,
            to_carol,
            alice: [a1, a2],
            dans: [d1, d2, d3],
            removes_dan,
        }
    })
}

/// Carol's checks, counting the signatures they verify.
struct Counting {
    inner: SealChecks,
    verified: Cell<usize>,
}

impl Checks for Counting {
    fn knows_suite(&self, suite: u64) -> bool {
        self.inner.knows_suite(suite)
    }
    fn verify(&self, change: &Change) -> Result<(), Stop> {
        self.verified.set(self.verified.get() + 1);
        self.inner.verify(change)
    }
    fn is_member(&self, change: &Change) -> bool {
        self.inner.is_member(change)
    }
    fn open(&self, change: &Change) -> Result<Payload, Stop> {
        self.inner.open(change)
    }
    fn still_opens(&self, change: &Change) -> Result<(), Stop> {
        self.inner.still_opens(change)
    }
    fn open_folded(&self, change: &Change) -> Result<Payload, Stop> {
        self.inner.open_folded(change)
    }
    fn may_unfold(&self, fields: &HeaderFields) -> bool {
        self.inner.may_unfold(fields)
    }
    fn still_no_key(&self, fields: &HeaderFields) -> bool {
        self.inner.still_no_key(fields)
    }
    fn space_model_id(&self) -> Option<[u8; 16]> {
        self.inner.space_model_id()
    }
    fn other_account(&self, fields: &HeaderFields) -> bool {
        self.inner.other_account(fields)
    }
    fn take_accounts_changed(&mut self) -> BTreeSet<MemberId> {
        self.inner.take_accounts_changed()
    }
    fn add_control(&mut self, change: &Change) {
        self.inner.add_control(change)
    }
    fn add_controls(&mut self, changes: &[Change]) {
        self.inner.add_controls(changes)
    }
}

/// Carol's copy: the frames it received, and its log, checks and fold
/// after them. Cloning replays the frames, since checks hold Carol's
/// secret key and are not `Clone`.
struct Copy {
    received: Vec<Vec<u8>>,
    log: Log,
    checks: Counting,
    fold: Recorder,
}

impl Default for Copy {
    fn default() -> Copy {
        let space = pool().space;
        Copy {
            received: Vec::new(),
            log: Log::new(space),
            checks: Counting {
                inner: SealChecks::new(space, space::key(CAROL)),
                verified: Cell::new(0),
            },
            fold: Recorder::default(),
        }
    }
}

impl Clone for Copy {
    fn clone(&self) -> Copy {
        let mut copy = Copy::default();
        for frame in &self.received {
            copy.receive(frame);
        }
        copy
    }
}

impl Copy {
    fn receive(&mut self, frame: &[u8]) {
        self.log
            .receive(frame, &mut self.checks, &mut self.fold)
            .expect("every pooled frame is appended");
        self.received.push(frame.to_vec());
    }

    /// The signatures the checks verify while the copy receives `change`.
    fn verified_receiving(&mut self, change: &Change) -> usize {
        let before = self.checks.verified.get();
        self.receive(change.bytes());
        self.checks.verified.get() - before
    }

    fn state(&self, change: &Change) -> Option<State> {
        self.log.state(change.id()).cloned()
    }

    /// The state of each change, by change id, so that the order in which
    /// the log holds them does not count.
    fn states(&self) -> BTreeMap<ChangeId, Option<State>> {
        let log = &self.log;
        log.after(Position::START, &mut NoFrames)
            .map(|(_, change)| (change.id(), log.state(change.id()).cloned()))
            .collect()
    }
}

impl std::fmt::Debug for Copy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Copy")
            .field("states", &self.states())
            .field("folded", &self.fold.folded)
            .field("checks", &self.checks.inner)
            .finish()
    }
}

impl Mergeable for Copy {
    type Change = Vec<u8>;
    type Read = String;

    fn apply(&mut self, op: &Op<Vec<u8>>) {
        self.receive(&op.body);
    }

    /// The state of every change, the folded operations, the keys the
    /// checks hold and the control state: equal copies, equal bytes.
    fn state_bytes(&self) -> Vec<u8> {
        let checks = &self.checks.inner;
        let mut bytes = format!("{:?}", (self.states(), &self.fold, checks)).into_bytes();
        bytes.extend(checks.resolved().encode());
        bytes
    }

    fn read(&self) -> String {
        format!("{:?}", self.states())
    }

    /// The log keeps every change it receives, folded, parked or rejected:
    /// none is replaced or lost.
    fn outcome(&self, _: OpId) -> Outcome {
        Outcome::Visible
    }
}

fn no_key() -> Option<State> {
    Some(State::Rejected(RejectReason::NoKey))
}

fn folded() -> Option<State> {
    Some(State::Folded { parked: Vec::new() })
}

#[test]
fn an_add_that_gives_no_key_verifies_no_change_that_waits_for_one_again() {
    let pool = pool();
    let mut copy = Copy::default();
    // The genesis and Bob's add, which Dan's add depends on.
    copy.receive(pool.genesis.bytes());
    copy.receive(pool.changes[1].bytes());
    for change in &pool.alice {
        copy.receive(change.bytes());
    }
    let [d1, ..] = &pool.dans;
    copy.receive(d1.bytes());
    assert_eq!(copy.state(&pool.alice[0]), no_key());

    // Carol's add verifies itself and Dan's change, whose author is still
    // unknown, but not Alice's two changes, which still have no key.
    assert_eq!(copy.verified_receiving(&pool.carol), 2);
    // Dan's add makes his change wait for the key as well.
    assert_eq!(copy.verified_receiving(&pool.dan), 2);
    assert_eq!(copy.state(d1), no_key());

    // The envelope checks every change that waits for its key.
    assert_eq!(copy.verified_receiving(&pool.to_carol), 4);
    for change in pool.alice.iter().chain([d1]) {
        assert_eq!(copy.state(change), folded());
    }
}

#[test]
fn a_removal_before_the_key_still_rejects_what_its_cutoff_excludes() {
    let pool = pool();
    let [d1, d2, _] = &pool.dans;
    let mut copy = Copy::default();
    for change in [&pool.changes[0], &pool.changes[1], &pool.dan, &pool.carol] {
        copy.receive(change.bytes());
    }
    copy.receive(d1.bytes());
    copy.receive(d2.bytes());
    assert_eq!([copy.state(d1), copy.state(d2)], [no_key(), no_key()]);

    copy.receive(pool.removes_dan.bytes());
    let not_member = Some(State::Rejected(RejectReason::NotMember));
    assert_eq!([copy.state(d1), copy.state(d2)], [no_key(), not_member]);

    // The same as a copy that received the key first.
    copy.receive(pool.to_carol.bytes());
    let mut early = Copy::default();
    for change in [&pool.genesis, &pool.changes[1], &pool.dan, &pool.carol] {
        early.receive(change.bytes());
    }
    for change in [&pool.to_carol, &pool.removes_dan, d1, d2] {
        early.receive(change.bytes());
    }
    assert_eq!(early.states(), copy.states());
    assert_eq!(early.fold, copy.fold);
}

#[test]
fn a_copy_that_receives_the_log_before_its_key_ends_as_one_that_held_it_first() {
    let pool = pool();
    let mut late = Copy::default();
    // The log in order, with both envelopes last.
    let (envelopes, rest): (Vec<&Change>, Vec<&Change>) = pool
        .changes
        .iter()
        .partition(|c| c.id() == pool.to_carol.id() || c.id() == pool.changes[10].id());
    for change in rest.iter().chain(&envelopes) {
        late.receive(change.bytes());
    }
    let mut early = Copy::default();
    for change in &pool.changes {
        early.receive(change.bytes());
    }
    assert_eq!(late.state_bytes(), early.state_bytes());
}

/// Any change of the pool, by any member.
fn change(_member: u8) -> proptest::strategy::BoxedStrategy<Vec<u8>> {
    use proptest::prelude::*;
    (0..pool().changes.len())
        .prop_map(|i| pool().changes[i].bytes().to_vec())
        .boxed()
}

#[test]
fn every_copy_ends_in_the_same_state_in_any_order() {
    let config = Config {
        members: 4,
        max_changes_per_member: 7,
        cases: 48,
        ..Config::default()
    };
    let result = convergence::check::<Copy, _>(&config, &independent(change));
    assert!(result.is_ok(), "{}", result.unwrap_err());
}
