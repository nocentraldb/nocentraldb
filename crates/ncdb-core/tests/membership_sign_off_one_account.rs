//! Which accounts count against "a space with one account" (RFC 0008,
//! "Roles and rights" and "A provisional erasure in a space with one
//! account"; Carsten, 2026-12-13, NOC-958): an account other than the
//! performer's counts only if one of its members could sign off the
//! erasure in the state of the shred's causal past. A reader never counts.
//! A writer counts only while no account other than the performer's holds
//! an admin member. Wherever no other account counts, the performer's own
//! account signs off, and the shred is provisional.

#[path = "support/space.rs"]
mod space;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::change::Change;
use ncdb_core::membership::{Role, SignOff, SignedOff, Verdict, resolve};

use space::{Space, account, id, other_account, person};

/// The space's creator, of the performer's account.
const ALICE: u8 = 1;
/// The performer, of the performer's account.
const BOB: u8 = 2;
/// A member of a second account.
const CAROL: u8 = 3;
/// A member of a third account.
const DAVE: u8 = 4;

/// Alice creates the space as `alice`, Bob joins as a writer, and each of
/// `others` joins with its role, of the account given by number; then Bob
/// writes person key 1. The space and its changes, the person key last.
fn space(alice: Role, others: &[(u8, u8, Role)]) -> (Space, Vec<Change>) {
    let mut s = Space::new(ALICE);
    let g = s.genesis.clone();
    let mut held = vec![g.clone()];
    let bob = s.add(ALICE, BOB, Role::Writer, &[&g]);
    held.push(bob);
    for (who, of, role) in others {
        s.certify_by(*who, other_account(*of));
        let last = held.last().unwrap().clone();
        held.push(s.add(ALICE, *who, *role, &[&last]));
    }
    if alice != Role::Admin {
        let last = held.last().unwrap().clone();
        let cutoff = s.sequence(ALICE);
        held.push(s.set_role(ALICE, ALICE, alice, cutoff, &[&last]));
    }
    let last = held.last().unwrap().clone();
    held.push(s.person_key(BOB, 1, 0xc1, &[&last]));
    (s, held)
}

/// What Bob's own account's sign-off makes of a shred in `held`, by the
/// check before writing and by the verdict of the shred written with it.
fn own_sign_off(mut s: Space, held: Vec<Change>) -> Option<SignedOff> {
    let state = resolve(s.space, held.iter());
    let sign_off = SignOff::sign(&account(), s.space, person(1), id(BOB));
    let checked = state.sign_off(s.space, id(BOB), person(1), &sign_off);
    let shred = s.shred_with(BOB, 1, sign_off, &[held.last().unwrap()]);
    let written = resolve(s.space, held.iter().chain([&shred]));
    let verdict = written.verdict(shred.id()).copied();
    let provisional = written
        .person_key(person(1))
        .is_some_and(|key| key.provisional);
    let judged = match verdict {
        Some(Verdict::Accepted) if provisional => Some(SignedOff::Provisional),
        Some(Verdict::Accepted) => Some(SignedOff::Final),
        _ => None,
    };
    assert_eq!(checked, judged, "the check says what the fold judges");
    judged
}

#[test]
fn a_reader_of_another_account_does_not_count() {
    let (s, held) = space(Role::Admin, &[(CAROL, 1, Role::Reader)]);
    assert_eq!(own_sign_off(s, held), Some(SignedOff::Provisional));
}

#[test]
fn readers_of_several_other_accounts_do_not_count() {
    let (s, held) = space(
        Role::Admin,
        &[(CAROL, 1, Role::Reader), (DAVE, 2, Role::Reader)],
    );
    assert_eq!(own_sign_off(s, held), Some(SignedOff::Provisional));
}

#[test]
fn an_admin_of_another_account_counts() {
    let (s, held) = space(Role::Admin, &[(CAROL, 1, Role::Admin)]);
    assert_eq!(own_sign_off(s, held), None);
}

#[test]
fn an_admin_of_another_account_counts_beside_a_reader_of_a_third() {
    let (s, held) = space(
        Role::Admin,
        &[(CAROL, 1, Role::Reader), (DAVE, 2, Role::Admin)],
    );
    assert_eq!(own_sign_off(s, held), None);
}

#[test]
fn a_writer_and_an_admin_of_other_accounts_count() {
    let (s, held) = space(
        Role::Admin,
        &[(CAROL, 1, Role::Writer), (DAVE, 2, Role::Admin)],
    );
    assert_eq!(own_sign_off(s, held), None);
}

#[test]
fn a_writer_of_another_account_counts_while_only_the_performers_account_holds_an_admin() {
    let (s, held) = space(Role::Admin, &[(CAROL, 1, Role::Writer)]);
    assert_eq!(own_sign_off(s, held), None);
}

#[test]
fn a_writer_of_another_account_counts_in_a_space_without_an_admin() {
    let (s, held) = space(Role::Writer, &[(CAROL, 1, Role::Writer)]);
    assert_eq!(own_sign_off(s, held), None);
}

#[test]
fn a_space_whose_members_all_belong_to_the_performers_account_stays_provisional() {
    let (s, held) = space(Role::Admin, &[]);
    assert_eq!(own_sign_off(s, held), Some(SignedOff::Provisional));
}
