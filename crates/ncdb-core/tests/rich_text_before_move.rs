//! A moved object's rich-text field as its winning move saw it (NOC-581):
//! the document the operations in the move's causal past fold to, which a
//! move back compares with the current one to write no update for an
//! unchanged field. A later edit is not in it. Whatever the copy could hold
//! differently is unsure, and the move back is refused: an operation on
//! the field that parks, one that gives an item id other content, and a
//! rejected change in that past.
#![cfg(ncdb_rich_text)]

mod rich_text_support;
mod support;

#[path = "support/member.rs"]
mod member;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::basic::Write;
use ncdb_core::cbor::{Key, Value};
use ncdb_core::change::{Change, Operation, Payload};
use ncdb_core::clock::Hlc;
use ncdb_core::field::FieldType;
use ncdb_core::field_op;
use ncdb_core::ids::{ChangeId, ObjectId, OperationId, SpaceId};
use ncdb_core::model_lock::{self, ModelLock};
use ncdb_core::moves::{self, Unsure};
use ncdb_core::rich_text::{RichText, client_id};
use ncdb_core::view::model::Model;

use member::*;
use rich_text_support::{add_block, doc, type_text};

const T: ObjectId = ObjectId([0x11; 16]);
const NEW: SpaceId = SpaceId([0x5a; 16]);
const BODY: &str = FIELD;
const NONCE: [u8; 8] = [3; 8];

/// The view tests' model, with the task's title a rich-text field: the
/// one field the test double's fold knows.
fn model() -> Model {
    let mut lock = ModelLock::from_json(include_str!("view/model.lock.json")).unwrap();
    let mut field = lock.field(COLLECTION, FIELD).unwrap().clone();
    field.kind = model_lock::Kind::RichText;
    field.rule = 1;
    let task = lock.collections.get_mut(COLLECTION).unwrap();
    task.fields.insert(BODY.into(), field);
    // A rich-text field cannot be indexed.
    task.indexes
        .retain(|_, index| index.fields.iter().all(|f| f.field != FIELD));
    Model::from_lock(&lock).unwrap()
}

fn client(who: u8) -> u64 {
    client_id(&member(who), &NONCE)
}

/// Operation 5 on the task's body: `update`, adding items under `owner`'s
/// client id.
fn body(owner: u8, update: &[u8]) -> Operation {
    Operation::new(
        T,
        COLLECTION.to_owned(),
        Some(BODY.to_owned()),
        5,
        Some(Value::Map(
            [
                (Key::Unsigned(1), Value::Bytes(update.to_vec())),
                (
                    Key::Unsigned(2),
                    Value::Map(
                        [(Key::Unsigned(client(owner)), Value::Bytes(NONCE.to_vec()))].into(),
                    ),
                ),
            ]
            .into(),
        )),
    )
}

fn move_to(space: SpaceId) -> Operation {
    let write = Write {
        id: OperationId {
            change: ChangeId([0; 32]),
            position: 0,
        },
        author: member(0),
        stamp: Hlc(0),
        value: Value::Bytes(space.0.to_vec()),
        replaces: Default::default(),
    };
    field_op::move_object(T, COLLECTION, &write)
}

/// A change of `author` at `clock` that depends on `after`.
fn change(
    author: u8,
    sequence: u64,
    clock: u64,
    after: &[&[u8]],
    operations: Vec<Operation>,
) -> Vec<u8> {
    let dependencies = after
        .iter()
        .map(|f| Change::decode(f).unwrap().id())
        .collect();
    let payload = Payload::new(Hlc(clock), dependencies, operations).encode();
    frame(sealed_header(author, sequence, 0, payload), GOOD)
}

/// A copy whose authors 0 to 3 write at generation 0.
fn copy(frames: &[&[u8]]) -> Member {
    let mut m = Member::default();
    m.control.keys.insert(0);
    m.control.members = (0..4).map(|n| (member(n), 0)).collect();
    for frame in frames {
        let _ = m.log.receive(frame, &mut m.control, &mut m.fold);
    }
    m
}

/// The body before the move, as Markdown, or why it is unsure.
fn before(frames: &[&[u8]]) -> Result<String, Unsure> {
    let m = copy(frames);
    moves::rich_text_before_move(
        &m.log,
        &m.control,
        &mut ncdb_core::log::NoFrames,
        &model(),
        COLLECTION,
        T,
        BODY,
    )
    .map(|state| RichText.read(&state).markdown)
}

#[test]
fn the_document_before_the_move_is_what_the_move_saw_without_a_later_edit() {
    let one = doc(client(1));
    let created = change(
        1,
        1,
        1,
        &[],
        vec![
            field_op::create(T, COLLECTION),
            body(1, &add_block(&one, "paragraph", "first")),
        ],
    );
    let two = doc(client(2));
    let _ = two
        .transact_mut()
        .apply_update(yrs::Update::decode_v1(&one_state(&one)).unwrap());
    let typed = change(
        2,
        1,
        2,
        &[&created],
        vec![body(2, &type_text(&two, 0, 5, " line"))],
    );
    let moved = change(1, 2, 3, &[&typed], vec![move_to(NEW)]);
    // A later edit: it does not depend on the move.
    let later = change(
        3,
        1,
        4,
        &[&typed],
        vec![body(3, &add_block(&doc(client(3)), "paragraph", "later"))],
    );

    assert_eq!(
        before(&[&created, &typed, &moved, &later]).unwrap(),
        "first line"
    );
    assert_eq!(
        before(&[&created, &typed, &later, &moved]).unwrap(),
        "first line",
        "in any order"
    );
}

#[test]
fn an_object_that_is_not_moved_has_no_document_before_a_move() {
    let created = change(
        1,
        1,
        1,
        &[],
        vec![
            field_op::create(T, COLLECTION),
            body(1, &add_block(&doc(client(1)), "paragraph", "first")),
        ],
    );
    assert_eq!(before(&[&created]), Err(Unsure::NotMoved));
}

#[test]
fn an_operation_that_parks_in_the_moves_past_is_unsure() {
    let created = change(1, 1, 1, &[], vec![field_op::create(T, COLLECTION)]);
    // Author 2 writes items under author 1's client id: the fold parks it.
    let forged = change(
        2,
        1,
        2,
        &[&created],
        vec![body(1, &add_block(&doc(client(1)), "paragraph", "forged"))],
    );
    let moved = change(1, 2, 3, &[&forged], vec![move_to(NEW)]);
    assert_eq!(before(&[&created, &forged, &moved]), Err(Unsure::Parked));
}

#[test]
fn an_item_id_given_other_content_in_the_moves_past_is_unsure() {
    let created = change(1, 1, 1, &[], vec![field_op::create(T, COLLECTION)]);
    // Two documents under author 1's client id from clock 0: the same item
    // ids with other text.
    let a = change(
        1,
        2,
        2,
        &[&created],
        vec![body(1, &add_block(&doc(client(1)), "paragraph", "one"))],
    );
    let b = change(
        1,
        3,
        3,
        &[&a],
        vec![body(1, &add_block(&doc(client(1)), "paragraph", "two"))],
    );
    let moved = change(1, 4, 4, &[&b], vec![move_to(NEW)]);
    assert_eq!(before(&[&created, &a, &b, &moved]), Err(Unsure::Twice));
}

#[test]
fn a_rejected_change_in_the_moves_past_is_unsure() {
    let created = change(
        1,
        1,
        1,
        &[],
        vec![
            field_op::create(T, COLLECTION),
            body(1, &add_block(&doc(client(1)), "paragraph", "first")),
        ],
    );
    // Author 9 is no member: the copy rejects the change.
    let rejected = change(
        9,
        1,
        2,
        &[&created],
        vec![body(9, &add_block(&doc(client(9)), "paragraph", "no"))],
    );
    let moved = change(1, 2, 3, &[&created, &rejected], vec![move_to(NEW)]);
    assert_eq!(
        before(&[&created, &rejected, &moved]),
        Err(Unsure::Rejected)
    );
}

/// The whole state of `doc` as one update.
fn one_state(doc: &yrs::Doc) -> Vec<u8> {
    use yrs::{ReadTxn, StateVector, Transact};
    doc.transact()
        .encode_state_as_update_v1(&StateVector::default())
}

use yrs::Transact as _;
use yrs::updates::decoder::Decode as _;
