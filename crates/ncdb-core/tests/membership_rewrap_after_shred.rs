//! A person-key entry that an accepted shred of its id did not see is
//! rejected, unless it saw an accepted take-back of that shred (RFC 0008,
//! "The function", step 5; RFC 0003, "Removing a member and rotating the
//! space key", step 3; Carsten, 2026-12-13, NOC-962): once a person's key
//! is shredded, nobody may recognize that person again, so a rotation
//! during the 7 days does not pass the key to the new generation, and the
//! copy and the relay reject a re-wrap that tries. After a take-back the
//! person is no longer erased, and a re-wrap written after it stands. After
//! a finalize the key is destroyed, and a re-wrap stays rejected. Every
//! order of the same set gives the same state, and a [`Resolver`] that adds
//! the re-wrap to the set it already folded gives what `resolve` gives.

#[path = "support/space.rs"]
mod space;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::change::Change;
use ncdb_core::membership::{
    Entry, ErasureDecision, PersonKey, Rejection, Resolved, Resolver, Role, Verdict, resolve,
};

use space::{Space, Who, account, person};

/// The space's creator, an admin of the default account, who rotates.
const ALICE: Who = 1;
/// A writer of the default account, who performs the erasure.
const BOB: Who = 2;
/// The commitment byte of person 1's key.
const COMMITMENT: u8 = 0xc1;

/// A one-account space where Bob holds person 1's key and erases it
/// provisionally (shred X). Returns the space, every change so far and X.
fn erased() -> (Space, Vec<Change>, Change) {
    let mut s = Space::new(ALICE);
    let g = s.genesis.clone();
    let bob = s.add(ALICE, BOB, Role::Writer, &[&g]);
    let key = s.person_key(BOB, 1, COMMITMENT, &[&bob]);
    let x = s.shred(BOB, 1, &account(), &[&key]);
    (s, vec![g, bob, key, x.clone()], x)
}

fn decide(s: &mut Space, shred: &Change, finalize: bool, deps: &[&Change]) -> Change {
    let entry = Entry::ErasureDecision(ErasureDecision {
        shred: shred.id(),
        finalize,
    });
    s.write(ALICE, entry, deps)
}

/// Alice rotates after `deps` and re-wraps person 1's key under the new
/// generation, as a rotation does. Returns the key chain entry and the
/// re-wrap.
fn rotate_and_rewrap(s: &mut Space, deps: &[&Change]) -> (Change, Change) {
    let first = s.first_generation;
    let (chain, fresh) = s.rotate(ALICE, &[first], deps);
    let rewrap = s.person_key_at(ALICE, 1, COMMITMENT, fresh, &[&chain]);
    (chain, rewrap)
}

fn key(state: &Resolved) -> &PersonKey {
    state.person_key(person(1)).expect("person 1's key")
}

fn with(changes: &[Change], more: &[&Change]) -> Vec<Change> {
    let mut all = changes.to_vec();
    all.extend(more.iter().map(|c| (*c).clone()));
    all
}

/// `last` resolved in every order after `base`; every order gives the same
/// state, which is returned.
fn in_every_order(s: &Space, base: &[Change], last: &[Change]) -> Resolved {
    let mut orders: Vec<Vec<Change>> = vec![Vec::new()];
    for change in last {
        orders = orders
            .into_iter()
            .flat_map(|order| {
                (0..=order.len()).map(move |i| {
                    let mut next = order.clone();
                    next.insert(i, change.clone());
                    next
                })
            })
            .collect();
    }
    let states: Vec<Resolved> = orders
        .iter()
        .map(|order| resolve(s.space, base.iter().chain(order)))
        .collect();
    for state in &states[1..] {
        assert_eq!(state.encode(), states[0].encode(), "the copies differ");
    }
    states.into_iter().next().expect("one order")
}

/// The state of `before` plus `last` from a [`Resolver`] that folded
/// `before` first, checked against `resolve` of the whole set.
fn added(s: &Space, before: &[Change], last: &Change) -> Resolved {
    let mut resolver = Resolver::new(s.space);
    resolver.resolve(before.iter());
    let all = with(before, &[last]);
    let remembered = resolver.resolve(all.iter());
    assert_eq!(
        remembered.encode(),
        resolve(s.space, all.iter()).encode(),
        "the resolver gives what resolve gives"
    );
    remembered
}

#[test]
fn a_rewrap_during_the_7_days_is_rejected() {
    let (mut s, changes, x) = erased();
    let (chain, rewrap) = rotate_and_rewrap(&mut s, &[&x]);

    let state = added(&s, &with(&changes, &[&chain]), &rewrap);

    assert_eq!(state.verdict(chain.id()), Some(&Verdict::Accepted));
    assert_eq!(
        state.verdict(rewrap.id()),
        Some(&Verdict::Rejected(Rejection::Shredded(x.id())))
    );
    assert_eq!(key(&state).records.len(), 1, "the record before the shred");
}

#[test]
fn a_rewrap_after_a_take_back_stands() {
    let (mut s, changes, x) = erased();
    let take_back = decide(&mut s, &x, false, &[&x]);
    let (chain, rewrap) = rotate_and_rewrap(&mut s, &[&take_back]);

    let state = added(&s, &with(&changes, &[&take_back, &chain]), &rewrap);

    assert_eq!(state.verdict(rewrap.id()), Some(&Verdict::Accepted));
    let key = key(&state);
    assert!(!key.erased());
    assert_eq!(key.records.len(), 2, "the re-wrap's record is announced");
}

#[test]
fn a_rewrap_after_a_take_back_stands_in_every_order() {
    let (mut s, changes, x) = erased();
    let take_back = decide(&mut s, &x, false, &[&x]);
    let (chain, rewrap) = rotate_and_rewrap(&mut s, &[&take_back]);

    let state = in_every_order(&s, &changes, &[take_back, chain, rewrap.clone()]);

    assert_eq!(state.verdict(rewrap.id()), Some(&Verdict::Accepted));
}

#[test]
fn a_rewrap_concurrent_with_the_take_back_is_rejected_in_every_order() {
    let (mut s, changes, x) = erased();
    let take_back = decide(&mut s, &x, false, &[&x]);
    let (chain, rewrap) = rotate_and_rewrap(&mut s, &[&x]);

    let state = in_every_order(&s, &changes, &[take_back, chain, rewrap.clone()]);

    assert_eq!(
        state.verdict(rewrap.id()),
        Some(&Verdict::Rejected(Rejection::Shredded(x.id())))
    );
}

#[test]
fn a_rewrap_after_a_finalize_is_rejected() {
    let (mut s, changes, x) = erased();
    let finalize = decide(&mut s, &x, true, &[&x]);
    let (chain, rewrap) = rotate_and_rewrap(&mut s, &[&finalize]);

    let state = added(&s, &with(&changes, &[&finalize, &chain]), &rewrap);

    assert!(key(&state).destroyed());
    assert_eq!(
        state.verdict(rewrap.id()),
        Some(&Verdict::Rejected(Rejection::Shredded(x.id())))
    );
}

/// A finalize concurrent with the take-back wins over it, so the take-back
/// the re-wrap saw is rejected and the key is destroyed: the re-wrap is
/// rejected on every copy.
#[test]
fn a_rewrap_after_a_take_back_that_a_finalize_overturns_is_rejected() {
    let (mut s, changes, x) = erased();
    let take_back = decide(&mut s, &x, false, &[&x]);
    let finalize = decide(&mut s, &x, true, &[&x]);
    let (chain, rewrap) = rotate_and_rewrap(&mut s, &[&take_back]);

    let state = in_every_order(&s, &changes, &[take_back, finalize, chain, rewrap.clone()]);

    assert!(key(&state).destroyed());
    assert_eq!(
        state.verdict(rewrap.id()),
        Some(&Verdict::Rejected(Rejection::Shredded(x.id())))
    );
}

/// After a take-back, a later shred of the same key erases the person again,
/// and a re-wrap that shred did not see is rejected by it.
#[test]
fn a_rewrap_after_a_take_back_and_a_later_shred_is_rejected() {
    let (mut s, changes, x) = erased();
    let take_back = decide(&mut s, &x, false, &[&x]);
    let y = s.shred(BOB, 1, &account(), &[&take_back]);
    let (chain, rewrap) = rotate_and_rewrap(&mut s, &[&y]);

    let state = added(&s, &with(&changes, &[&take_back, &y, &chain]), &rewrap);

    assert_eq!(
        state.verdict(rewrap.id()),
        Some(&Verdict::Rejected(Rejection::Shredded(y.id())))
    );
}
