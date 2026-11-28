//! Authors of another account, until a dependency update (RFC 0013): with
//! the compiler cfg `ncdb_rich_text`, the fold parks a rich-text update by
//! a member of another account than the space's creating account, with a
//! reason of its own, before it is decoded. Every member that holds the
//! same changes parks the same ones, in any order of arrival; the
//! change's other operations fold. Once the rule is lifted, the parked
//! updates fold, and the field ends as it would had they folded on
//! arrival.
#![cfg(ncdb_rich_text)]

mod rich_text_support;
mod support;

#[path = "support/space.rs"]
mod space;
#[path = "support/view.rs"]
mod view_support;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::cbor::{Key, Value};
use ncdb_core::change::{Change, Operation};
use ncdb_core::checks::SealChecks;
use ncdb_core::field::FieldType;
use ncdb_core::field_op;
use ncdb_core::ids::{ObjectId, SpaceId};
use ncdb_core::keys::RecoveryKey;
use ncdb_core::log::{OperationParkReason, ParkedOperation, State};
use ncdb_core::membership::{AccountKeyStatement, Certificate, MemberKind, Role};
use ncdb_core::model_lock::{self, ModelLock};
use ncdb_core::rich_text::{RichText, client_id};
use ncdb_core::view::{FieldState, View};

use rich_text_support::{add_block, doc, type_text};
use space::Space;
use view_support::*;

/// The creator, of the creating account.
const A: u8 = 1;
/// A writer of the creating account.
const B: u8 = 2;
/// A writer of another account.
const C: u8 = 3;
const T: ObjectId = ObjectId([0x11; 16]);
const BODY: &str = "body";
const NONCE: [u8; 8] = [3; 8];

/// The view tests' lock, with a rich-text body on tasks.
fn lock_with_body() -> ModelLock {
    let mut lock = lock();
    let mut field = lock.field(TASK, RANK).unwrap().clone();
    field.kind = model_lock::Kind::RichText;
    field.rule = 1;
    let task = lock.collections.get_mut(TASK).unwrap();
    task.fields.insert(BODY.into(), field);
    lock
}

fn client(who: u8) -> u64 {
    client_id(&space::id(who), &NONCE)
}

/// Operation 5 on the task's body, listing `who`'s client id.
fn body_op(who: u8, update: &[u8]) -> Operation {
    let clients = [(Key::Unsigned(client(who)), Value::Bytes(NONCE.to_vec()))].into();
    Operation::new(
        T,
        TASK.to_owned(),
        Some(BODY.to_owned()),
        5,
        Some(Value::Map(
            [
                (Key::Unsigned(1), Value::Bytes(update.to_vec())),
                (Key::Unsigned(2), Value::Map(clients)),
            ]
            .into(),
        )),
    )
}

/// A space where A, the creator, made B of its own account and C of
/// another account writers, sent both the key and created the task.
fn space() -> (Space, Vec<Change>) {
    let mut space = Space::new(A);
    space.certify_by(C, space::other_account(1));
    let genesis = space.genesis.clone();
    let add_b = space.add(A, B, Role::Writer, &[&genesis]);
    let add_c = space.add(A, C, Role::Writer, &[&add_b]);
    let to_b = space.envelope(A, B, &[&add_c]);
    let to_c = space.envelope(A, C, &[&to_b]);
    let create = space.sealed(A, vec![field_op::create(T, TASK)]);
    (space, vec![genesis, add_b, add_c, to_b, to_c, create])
}

fn view_of(space: SpaceId, who: u8, changes: &[&Change]) -> View {
    let mut view = View::open_in_memory(&lock_with_body()).unwrap();
    let mut checks = SealChecks::new(space, space::key(who));
    for change in changes {
        view.receive(change.bytes(), &mut checks).unwrap();
    }
    view
}

/// The body's stored state, its bytes and what it reads as Markdown; empty
/// when no operation folded into it.
fn body(view: &View, space: SpaceId) -> (Vec<u8>, String) {
    let row = view.get(space, TASK, T).unwrap().expect("the task");
    match row.fields.get(BODY) {
        Some(FieldState::RichText(state)) => {
            (RichText.state_bytes(state), RichText.read(state).markdown)
        }
        _ => (Vec::new(), String::new()),
    }
}

fn parked_for_the_rule(position: u64) -> State {
    State::Folded {
        parked: vec![ParkedOperation {
            position,
            reason: OperationParkReason::RichTextOtherAccount,
        }],
    }
}

fn folded() -> State {
    State::Folded { parked: vec![] }
}

#[test]
fn a_rich_text_update_by_a_member_of_another_account_parks_with_a_reason_of_its_own() {
    let (mut space, setup) = space();
    let by_c = space.sealed(
        C,
        vec![body_op(C, &add_block(&doc(client(C)), "paragraph", "Hi"))],
    );
    let by_b = space.sealed(
        B,
        vec![body_op(B, &add_block(&doc(client(B)), "paragraph", "Yo"))],
    );
    let changes: Vec<&Change> = setup.iter().chain([&by_c, &by_b]).collect();
    let view = view_of(space.space, B, &changes);
    assert_eq!(
        view.state(space.space, by_c.id()),
        Some(parked_for_the_rule(0))
    );
    assert_eq!(view.state(space.space, by_b.id()), Some(folded()));
    assert_eq!(body(&view, space.space).1, "Yo");
    let counts = view.log(space.space).unwrap().state_counts();
    assert_eq!(
        counts
            .parked_operations
            .get(&OperationParkReason::RichTextOtherAccount),
        Some(&1)
    );
}

#[test]
fn the_other_operations_of_the_change_fold() {
    let (mut space, setup) = space();
    let other = ObjectId([0x22; 16]);
    let by_c = space.sealed(
        C,
        vec![
            field_op::create(other, TASK),
            body_op(C, &add_block(&doc(client(C)), "paragraph", "Hi")),
        ],
    );
    let changes: Vec<&Change> = setup.iter().chain([&by_c]).collect();
    let view = view_of(space.space, B, &changes);
    assert_eq!(
        view.state(space.space, by_c.id()),
        Some(parked_for_the_rule(1))
    );
    assert!(
        view.get(space.space, TASK, other).unwrap().is_some(),
        "the create folds"
    );
}

#[test]
fn two_members_park_the_same_changes_in_any_order_of_arrival() {
    let (mut space, setup) = space();
    let a = doc(client(A));
    let first = add_block(&a, "paragraph", "Hello");
    let c = doc(client(C));
    rich_text_support::apply(&c, &first);
    let by_a = space.sealed_at(A, 10 << 16, vec![body_op(A, &first)]);
    // C had seen A's paragraph and types into it.
    let by_c = space.sealed_at(
        C,
        11 << 16,
        vec![body_op(C, &type_text(&c, 0, 5, " there"))],
    );
    let by_c2 = space.sealed_at(
        C,
        12 << 16,
        vec![body_op(C, &add_block(&c, "paragraph", "P"))],
    );
    let b = doc(client(B));
    rich_text_support::apply(&b, &first);
    let by_b = space.sealed_at(B, 13 << 16, vec![body_op(B, &type_text(&b, 0, 0, "Oh. "))]);
    let orders = [
        [&by_a, &by_c, &by_c2, &by_b],
        [&by_b, &by_c2, &by_c, &by_a],
        [&by_c, &by_b, &by_a, &by_c2],
        [&by_c2, &by_a, &by_b, &by_c],
    ];
    let mut ends = Vec::new();
    for who in [B, C] {
        for order in &orders {
            let changes: Vec<&Change> = setup.iter().chain(order.iter().copied()).collect();
            let view = view_of(space.space, who, &changes);
            let states: Vec<_> = [&by_a, &by_c, &by_c2, &by_b]
                .iter()
                .map(|change| view.state(space.space, change.id()))
                .collect();
            assert_eq!(
                states,
                [
                    Some(folded()),
                    Some(parked_for_the_rule(0)),
                    Some(parked_for_the_rule(0)),
                    Some(folded()),
                ]
            );
            ends.push(body(&view, space.space));
        }
    }
    assert!(
        ends.windows(2).all(|w| w[0] == w[1]),
        "every copy holds the same bytes"
    );
    assert_eq!(ends[0].1, "Oh. Hello");
}

/// A certificate of `who` by `account`, carrying a statement of the
/// recovery key `code` for it.
fn certified(who: u8, account: &ed25519_dalek::SigningKey, code: u8) -> Certificate {
    let recovery = RecoveryKey::from_code(&[code; 16]);
    let statement = AccountKeyStatement::first(&recovery, account.verifying_key().to_bytes());
    Certificate::sign(account, space::id(who), MemberKind::Device).with_statement(statement)
}

#[test]
fn an_account_key_whose_statement_names_the_creators_recovery_key_is_the_creating_account() {
    // The creator's certificate and D's each carry a statement of one
    // recovery key, for two account keys: a new account key after a lost
    // device. E's names another recovery key.
    const D: u8 = 4;
    const E: u8 = 5;
    let creator = space::account();
    let new_key = space::other_account(2);
    let mut space = Space::with_certificate(A, certified(A, &creator, 9));
    let genesis = space.genesis.clone();
    let add_d = space.add_certified(A, D, Role::Writer, certified(D, &new_key, 9), &[&genesis]);
    let add_e = space.add_certified(A, E, Role::Writer, certified(E, &new_key, 8), &[&add_d]);
    let to_b = space.envelope(A, B, &[&add_e]);
    let create = space.sealed(A, vec![field_op::create(T, TASK)]);
    let by_d = space.sealed(
        D,
        vec![body_op(D, &add_block(&doc(client(D)), "paragraph", "D"))],
    );
    let by_e = space.sealed(
        E,
        vec![body_op(E, &add_block(&doc(client(E)), "paragraph", "E"))],
    );
    let add_b = space.add(A, B, Role::Reader, &[&genesis]);
    let changes = [
        &genesis, &add_b, &add_d, &add_e, &to_b, &create, &by_d, &by_e,
    ];
    let view = view_of(space.space, B, &changes);
    assert_eq!(view.state(space.space, by_d.id()), Some(folded()));
    assert_eq!(
        view.state(space.space, by_e.id()),
        Some(parked_for_the_rule(0))
    );
}

#[test]
fn the_account_is_read_from_the_add_that_admitted_the_author_under_the_changes_generation() {
    // C is first a member of the creating account, then, after a remove,
    // re-added under another account's certificate from a new generation.
    let mut space = Space::new(A);
    let genesis = space.genesis.clone();
    let add_b = space.add(A, B, Role::Writer, &[&genesis]);
    let add_c = space.add(A, C, Role::Writer, &[&add_b]);
    let to_b = space.envelope(A, B, &[&add_c]);
    let create = space.sealed(A, vec![field_op::create(T, TASK)]);
    let early = space.sealed(
        C,
        vec![body_op(C, &add_block(&doc(client(C)), "paragraph", "E"))],
    );
    let remove = space.remove(A, C, 1, &[&to_b]);
    let (rotate, next) = space.rotate(A, &[space.first_generation], &[&remove]);
    let to_b2 = space.envelope_at(A, B, next, &[&rotate]);
    space.certify_by(C, space::other_account(1));
    let again = space.add_at(A, C, Role::Writer, next, &[&to_b2]);
    let late = space.sealed_under(
        C,
        next,
        vec![body_op(C, &add_block(&doc(client(C)), "paragraph", "L"))],
    );
    let changes = [
        &genesis, &add_b, &add_c, &to_b, &create, &early, &remove, &rotate, &to_b2, &again, &late,
    ];
    let view = view_of(space.space, B, &changes);
    assert_eq!(view.state(space.space, early.id()), Some(folded()));
    assert_eq!(
        view.state(space.space, late.id()),
        Some(parked_for_the_rule(0))
    );
}

#[test]
fn once_the_rule_is_lifted_the_parked_updates_fold_as_if_on_arrival() {
    let (mut space, setup) = space();
    let a = doc(client(A));
    let first = add_block(&a, "paragraph", "Hello");
    let c = doc(client(C));
    rich_text_support::apply(&c, &first);
    let by_a = space.sealed_at(A, 10 << 16, vec![body_op(A, &first)]);
    let by_c = space.sealed_at(
        C,
        11 << 16,
        vec![body_op(C, &type_text(&c, 0, 5, " there"))],
    );
    let b = doc(client(B));
    rich_text_support::apply(&b, &first);
    let by_b = space.sealed_at(B, 12 << 16, vec![body_op(B, &type_text(&b, 0, 0, "Oh. "))]);
    let changes: Vec<&Change> = setup.iter().chain([&by_b, &by_c, &by_a]).collect();
    let id = space.space;
    let lifted = move |_| SealChecks::new(id, space::key(B)).without_other_account_rule();

    // Folded on arrival by a core that has lifted the rule.
    let mut fresh = View::open_in_memory(&lock_with_body()).unwrap();
    let mut checks = lifted(id);
    for change in &changes {
        fresh.receive(change.bytes(), &mut checks).unwrap();
    }
    assert_eq!(fresh.state(id, by_c.id()), Some(folded()));

    // Folded with the rule, then opened by a core that lifted it.
    let db = TempDb::new("rich-text-other-account-lifted");
    {
        let mut view = View::open(&db.0, &lock_with_body()).unwrap();
        let mut checks = SealChecks::new(id, space::key(B));
        for change in &changes {
            view.receive(change.bytes(), &mut checks).unwrap();
        }
        assert_eq!(view.state(id, by_c.id()), Some(parked_for_the_rule(0)));
        assert_eq!(body(&view, id).1, "Oh. Hello");
    }
    let reopened = View::open_with(&db.0, &lock_with_body(), lifted).unwrap();
    assert_eq!(reopened.state(id, by_c.id()), Some(folded()));
    assert_eq!(body(&reopened, id), body(&fresh, id));
    assert_eq!(body(&fresh, id).1, "Oh. Hello there");
}

#[test]
fn an_add_that_arrives_after_the_update_moves_its_verdict_alike_on_every_copy() {
    // A adds C twice, concurrently: once under the creating account and
    // once under another. Which add admits C's update depends on both, so
    // a copy that folded the update before the second add arrived judges
    // it again.
    let mut space = Space::new(A);
    let genesis = space.genesis.clone();
    let add_b = space.add(A, B, Role::Writer, &[&genesis]);
    let to_b = space.envelope(A, B, &[&add_b]);
    let first = space.add(A, C, Role::Writer, &[&to_b]);
    space.certify_by(C, space::other_account(1));
    let second = space.add(A, C, Role::Writer, &[&to_b]);
    let create = space.sealed(A, vec![field_op::create(T, TASK)]);
    let by_a = space.sealed_at(
        A,
        10 << 16,
        vec![body_op(A, &add_block(&doc(client(A)), "paragraph", "A"))],
    );
    let by_c = space.sealed_at(
        C,
        11 << 16,
        vec![body_op(C, &add_block(&doc(client(C)), "paragraph", "C"))],
    );
    let base = [&genesis, &add_b, &to_b, &create, &by_a];
    let orders: [Vec<&Change>; 3] = [
        vec![&first, &second, &by_c],
        vec![&first, &by_c, &second],
        vec![&second, &by_c, &first],
    ];
    let mut ends = Vec::new();
    for order in &orders {
        let changes: Vec<&Change> = base.iter().copied().chain(order.iter().copied()).collect();
        let view = view_of(space.space, B, &changes);
        ends.push((view.state(space.space, by_c.id()), body(&view, space.space)));
    }
    assert!(ends.windows(2).all(|w| w[0] == w[1]), "{ends:?}");
}
