//! A moved object's fields as its winning move saw them (RFC 0016,
//! "Moving back, and moving again"; NOC-562): the state each field of the
//! trace holds from the operations in the causal past of the move that
//! won, which a move back writes its difference to. A later edit is not in
//! it, so it stays a concurrent write after the move back; an object that
//! is not moved has none.

mod support;

#[path = "support/member.rs"]
mod member;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use std::collections::BTreeSet;

use ncdb_core::basic::{BasicValue, Kind, Write};
use ncdb_core::cbor::Value;
use ncdb_core::change::{Change, Operation, Payload};
use ncdb_core::clock::Hlc;
use ncdb_core::field_op;
use ncdb_core::ids::{ChangeId, ObjectId, OperationId, SpaceId};
use ncdb_core::model_lock::ModelLock;
use ncdb_core::moves;
use ncdb_core::view::model::{Field, FieldState, Model};

use member::*;

const T: ObjectId = ObjectId([0x11; 16]);
const NEW: SpaceId = SpaceId([0x5a; 16]);

fn model() -> Model {
    let lock = ModelLock::from_json(include_str!("view/model.lock.json")).unwrap();
    Model::from_lock(&lock).unwrap()
}

fn write(value: Value) -> Write {
    Write {
        id: OperationId {
            change: ChangeId([0; 32]),
            position: 0,
        },
        author: member(0),
        stamp: Hlc(0),
        value,
        replaces: BTreeSet::new(),
    }
}

fn title(value: &str) -> Operation {
    title_over(value, BTreeSet::new())
}

/// A title that replaces the writes `replaces`.
fn title_over(value: &str, replaces: BTreeSet<OperationId>) -> Operation {
    let text = BasicValue { kind: Kind::Text };
    let write = Write {
        replaces,
        ..write(Value::Text(value.into()))
    };
    field_op::encode(&text, &write, T, COLLECTION, FIELD)
}

fn move_to(space: SpaceId) -> Operation {
    field_op::move_object(T, COLLECTION, &write(Value::Bytes(space.0.to_vec())))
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

fn id(frame: &[u8], position: u64) -> OperationId {
    OperationId {
        change: Change::decode(frame).unwrap().id(),
        position,
    }
}

/// The ids of the live writes of `T`'s title before its move, in the copy
/// that received `frames`: the winner first, then each conflict.
fn title_before_move(frames: &[&[u8]]) -> Vec<OperationId> {
    let mut copy = Copy::default();
    for frame in frames {
        copy.receive(frame);
    }
    let model = model();
    let fields = moves::fields_before_move(
        &copy.0.log,
        &copy.0.control,
        &mut ncdb_core::log::NoFrames,
        &model,
        T,
    );
    let Some(FieldState::Basic(state)) = fields.get(FIELD) else {
        return Vec::new();
    };
    let Some(Field::Basic(text)) = model.field(COLLECTION, FIELD) else {
        panic!("the title is a basic value");
    };
    let read = ncdb_core::field::FieldType::read(text, state);
    read.value
        .into_iter()
        .chain(read.conflicts)
        .map(|entry| entry.id)
        .collect()
}

#[test]
fn the_fields_before_the_move_hold_what_the_move_saw() {
    let created = change(
        1,
        1,
        1,
        &[],
        vec![field_op::create(T, COLLECTION), title("a")],
    );
    let edited = change(
        2,
        1,
        2,
        &[&created],
        vec![title_over("b", BTreeSet::from([id(&created, 1)]))],
    );
    let moved = change(1, 2, 3, &[&edited], vec![move_to(NEW)]);
    assert_eq!(
        title_before_move(&[&created, &edited, &moved]),
        [id(&edited, 0)]
    );
}

#[test]
fn a_later_edit_is_not_among_the_fields_before_the_move() {
    let created = change(
        1,
        1,
        1,
        &[],
        vec![field_op::create(T, COLLECTION), title("a")],
    );
    let moved = change(1, 2, 3, &[&created], vec![move_to(NEW)]);
    let offline = change(2, 1, 4, &[&created], vec![title("offline")]);
    for order in [[&created, &moved, &offline], [&created, &offline, &moved]] {
        let order: Vec<&[u8]> = order.iter().map(|f| f.as_slice()).collect();
        assert_eq!(title_before_move(&order), [id(&created, 1)]);
    }
}

#[test]
fn an_object_that_is_not_moved_has_no_fields_before_a_move() {
    let created = change(
        1,
        1,
        1,
        &[],
        vec![field_op::create(T, COLLECTION), title("a")],
    );
    assert_eq!(title_before_move(&[&created]), Vec::<OperationId>::new());
}

/// One member's copy.
struct Copy(Member);

impl Default for Copy {
    fn default() -> Copy {
        let m = Member {
            control: Control::all(),
            ..Member::default()
        };
        Copy(m)
    }
}

impl Copy {
    fn receive(&mut self, frame: &[u8]) {
        let m = &mut self.0;
        m.log
            .receive(frame, &mut m.control, &mut m.fold)
            .expect("every frame is appended");
    }
}

impl Control {
    /// A control state that lets authors 0 to 3 write at generation 0.
    fn all() -> Control {
        let mut control = Control::default();
        control.keys.insert(0);
        control.members = (0..4).map(|n| (member(n), 0)).collect();
        control
    }
}
