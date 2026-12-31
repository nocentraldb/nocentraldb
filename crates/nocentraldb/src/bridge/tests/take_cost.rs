//! What the events around a bridge call cost (NOC-1105): a call that
//! changes nothing reads no status again, however many spaces the page
//! follows. `Bridge::handle_in_order` takes the events before and after
//! each call, and the wasm core takes them before each.

use ncdb_core::cbor::{self, Value};

use super::*;
use crate::sync::WATCH_READS;

/// The bridge with 30 followed spaces, one of them with a task, and every
/// event taken; the space with the task.
fn thirty_followed() -> (Bridge, Value) {
    let mut bridge = opened();
    let space = tasks(&mut bridge, &[(1, "open")]);
    ok(
        &mut bridge,
        "space.status",
        map(&[("space", space.clone())]),
    );
    ok(&mut bridge, "durability", map(&[]));
    for _ in 1..30 {
        let other = ok(&mut bridge, "spaces.create", map(&[]));
        ok(&mut bridge, "space.status", map(&[("space", other)]));
    }
    let events = bridge.events().expect("an open database");
    events.take();
    events.take();
    (bridge, space)
}

fn find(space: &Value) -> Vec<u8> {
    cbor::encode(&map(&[
        ("id", Value::Unsigned(7)),
        ("call", text("find")),
        (
            "args",
            map(&[
                ("space", space.clone()),
                (
                    "query",
                    map(&[
                        ("collection", text("tasks")),
                        ("index", text("byPriority")),
                        ("take", Value::Unsigned(1)),
                    ]),
                ),
            ]),
        ),
    ]))
}

fn reads() -> u64 {
    WATCH_READS.with(std::cell::Cell::get)
}

#[test]
fn a_call_that_changes_nothing_reads_no_status_again() {
    let (mut bridge, space) = thirty_followed();
    let request = find(&space);
    let before = reads();
    now(bridge.handle_in_order(&request));
    assert_eq!(reads() - before, 0, "status reads around a find");
}

#[test]
fn a_write_reads_the_statuses_again_and_sends_what_changed() {
    let (mut bridge, space) = thirty_followed();
    let before = reads();
    let op = super::fields::op("create", "tasks", None, map(&[("status", text("open"))]));
    let request = cbor::encode(&map(&[
        ("id", Value::Unsigned(7)),
        ("call", text("write")),
        (
            "args",
            map(&[("space", space), ("ops", Value::Array(vec![op]))]),
        ),
    ]));
    let sent: Vec<Value> = now(bridge.handle_in_order(&request))
        .iter()
        .map(|bytes| cbor::decode(bytes).unwrap())
        .collect();
    assert!(reads() > before, "a write reads again");
    assert!(
        sent.iter()
            .any(|message| field(message, "event") == Some(&text("sync"))),
        "the write's sync status: {sent:?}"
    );
}
