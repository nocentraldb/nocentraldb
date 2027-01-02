//! An open reads the log from the view's database once (NOC-693). Reading
//! it back, decoding each frame, is the step of an open that grows with
//! the log; a warm browser store of 10,000 changes spent about half of its
//! `nc.open` reading it three times, once for each pass that might need it.

mod support;

#[path = "support/member.rs"]
mod member;
#[path = "support/view.rs"]
mod view_support;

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
use ncdb_core::ids::{ChangeId, ObjectId, OperationId};
use ncdb_core::open_marks::recorded;
use ncdb_core::view::View;

use member::*;
use view_support::*;

fn title(object: ObjectId, value: &str) -> Operation {
    let write = Write {
        id: OperationId {
            change: ChangeId([0; 32]),
            position: 0,
        },
        author: member(0),
        stamp: Hlc(0),
        value: Value::Text(value.into()),
        replaces: BTreeSet::new(),
    };
    let text = BasicValue { kind: Kind::Text };
    field_op::encode(&text, &write, object, TASK, TITLE)
}

/// A change of member 1 that creates the task `n`.
fn created(n: u8, after: Option<&[u8]>) -> Vec<u8> {
    let object = ObjectId([n; 16]);
    let dependencies = after
        .map(|f| Change::decode(f).unwrap().id())
        .into_iter()
        .collect();
    let operations = vec![field_op::create(object, TASK), title(object, "t")];
    let payload = Payload::new(Hlc(u64::from(n)), dependencies, operations).encode();
    frame(sealed_header(1, u64::from(n), 0, payload), GOOD)
}

fn checks() -> Control {
    let mut control = Control::default();
    control.keys.insert(0);
    control.members = (0..3).map(|n| (member(n), 0)).collect();
    control
}

#[test]
fn a_reopen_with_checks_reads_the_log_once() {
    let db = TempDb::new("open-reads-log-once");
    {
        let mut view = View::open_with(&db.0, &lock(), |_| checks()).unwrap();
        let mut control = checks();
        let mut previous: Option<Vec<u8>> = None;
        for n in 1..=3 {
            let frame = created(n, previous.as_deref());
            view.receive(&frame, &mut control).unwrap();
            previous = Some(frame);
        }
    }

    let (view, marks) = recorded(|| View::open_with(&db.0, &lock(), |_| checks()).unwrap());
    assert_eq!(view.log(SPACE).unwrap().len(), 3, "the log is read back");
    let loads = marks.iter().filter(|mark| **mark == "log.load").count();
    assert_eq!(loads, 1, "the open read the log {loads} times: {marks:?}");
}

/// A change of member 1 that creates the task `n` and writes a field the
/// lock does not have, which the fold parks as an unknown field.
fn created_with_unknown_field(n: u8) -> Vec<u8> {
    let object = ObjectId([n; 16]);
    let write = Write {
        id: OperationId {
            change: ChangeId([0; 32]),
            position: 0,
        },
        author: member(0),
        stamp: Hlc(0),
        value: Value::Text("later".into()),
        replaces: BTreeSet::new(),
    };
    let unknown = field_op::encode(
        &BasicValue { kind: Kind::Text },
        &write,
        object,
        TASK,
        "nickname",
    );
    let operations = vec![field_op::create(object, TASK), title(object, "t"), unknown];
    let payload = Payload::new(Hlc(u64::from(n)), BTreeSet::new(), operations).encode();
    frame(sealed_header(1, u64::from(n), 0, payload), GOOD)
}

/// An operation parked as unknown that the model does not know either is
/// looked at again only by the first open after it arrived (NOC-1122):
/// later opens read the log once, as before.
#[test]
fn a_field_the_model_does_not_know_is_not_looked_at_again_on_every_open() {
    let db = TempDb::new("open-reads-log-once-unknown");
    {
        let mut view = View::open_with(&db.0, &lock(), |_| checks()).unwrap();
        let mut control = checks();
        view.receive(&created_with_unknown_field(1), &mut control)
            .unwrap();
    }
    drop(View::open_with(&db.0, &lock(), |_| checks()).unwrap());

    let (_view, marks) = recorded(|| View::open_with(&db.0, &lock(), |_| checks()).unwrap());
    let loads = marks.iter().filter(|mark| **mark == "log.load").count();
    assert_eq!(loads, 1, "the open read the log {loads} times: {marks:?}");
}
