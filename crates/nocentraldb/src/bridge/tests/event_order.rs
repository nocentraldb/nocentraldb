//! The order of answers and events the page sees (NOC-1102): a change the
//! database folded before a call reaches the page before that call's
//! answer, so `spaces.list` or `find` never knows a removal that the
//! page's `spaces` listener has not heard of yet. The Tauri plugin's host
//! sends what `Bridge::handle_in_order` gives, in that order.

use std::str::FromStr;

use ncdb_core::cbor::{self, Value};

use super::{field, map, text};
use crate::bridge::{Bridge, asks};
use crate::members::{AddMember, Role};
use crate::sync::tests::support::{LocalRelay, eventually, now, open_with, synced};

fn request(call: &str, args: Value) -> Vec<u8> {
    cbor::encode(&map(&[
        ("id", Value::Unsigned(7)),
        ("call", text(call)),
        ("args", args),
    ]))
}

/// Whether a `spaces` event or a `spaces.list` answer lists `space` with
/// no role: the member was removed from it.
fn removed_in(list: &Value, space: &Value) -> bool {
    let Value::Array(entries) = list else {
        panic!("a list: {list:?}")
    };
    entries.iter().any(|entry| {
        field(entry, "id") == Some(space) && field(entry, "role") == Some(&Value::Null)
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_folded_before_a_call_reaches_the_page_before_its_answer() {
    let relay = LocalRelay::start().await;
    let a = open_with(1, &relay.url(), crate::sync::tests::support::LOCK).await;
    let b = open_with(2, &relay.url(), crate::sync::tests::support::LOCK).await;
    let space = now(b.spaces().create()).unwrap();
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    now(space.members().add(&now(a.invitation()), writer)).unwrap();
    synced(&b).await;
    eventually("A holds the space", || {
        now(a.spaces().list())
            .unwrap()
            .iter()
            .any(|info| info.id == space.id())
    })
    .await;

    let handle = a.clone();
    let member = a.member();
    let mut bridge = Bridge::new();
    let _ = bridge.adopt(a, asks::Asks::default());
    let followed = bridge
        .handle_in_order(&request("spaces.follow", map(&[])))
        .await;
    assert!(!followed.is_empty());

    // B removes A; A folds the removal, and the page has not taken its
    // events since.
    now(space.members().remove(member)).unwrap();
    synced(&b).await;
    eventually("A folded its removal", || {
        now(handle.spaces().list())
            .unwrap()
            .iter()
            .any(|info| info.id == space.id() && info.role.is_none())
    })
    .await;

    let removed = Value::Text(space.id().to_string());
    let sent: Vec<Value> = bridge
        .handle_in_order(&request("spaces.list", map(&[])))
        .await
        .iter()
        .map(|bytes| cbor::decode(bytes).unwrap())
        .collect();
    let answer = sent
        .iter()
        .position(|message| field(message, "id") == Some(&Value::Unsigned(7)))
        .expect("the answer");
    assert!(
        removed_in(field(&sent[answer], "ok").unwrap(), &removed),
        "the answer knows the removal"
    );
    let heard = sent
        .iter()
        .position(|message| {
            field(message, "event") == Some(&text("spaces"))
                && removed_in(field(message, "spaces").unwrap(), &removed)
        })
        .expect("a spaces event with the removal");
    assert!(
        heard < answer,
        "the page hears of the removal before the answer that knows it: {sent:?}"
    );
}

/// What a write changes in the reports a page reads at once, the sync
/// status and the durability, reaches the page before the write's answer
/// (NOC-1098): a page that reads `db.sync.current()` when the write
/// resolves already counts it, whatever else ran in the worker meanwhile.
/// stored_files.rs shows the same of the space's status.
#[test]
fn the_reports_a_write_changes_reach_the_page_before_its_answer() {
    let mut bridge = super::opened();
    let space = super::ok(&mut bridge, "spaces.create", map(&[]));
    super::ok(
        &mut bridge,
        "space.status",
        map(&[("space", space.clone())]),
    );
    super::ok(&mut bridge, "durability", map(&[]));
    bridge.events().expect("an open database").take();

    let op = super::fields::op("create", "tasks", None, map(&[("status", text("open"))]));
    let write = cbor::encode(&map(&[
        ("id", Value::Unsigned(7)),
        ("call", text("write")),
        (
            "args",
            map(&[("space", space.clone()), ("ops", Value::Array(vec![op]))]),
        ),
    ]));
    let sent: Vec<Value> = super::now(bridge.handle_in_order(&write))
        .iter()
        .map(|bytes| cbor::decode(bytes).unwrap())
        .collect();
    let answer = sent
        .iter()
        .position(|message| field(message, "id") == Some(&Value::Unsigned(7)))
        .expect("the answer");
    for kind in ["sync", "durability"] {
        let heard = sent
            .iter()
            .position(|message| field(message, "event") == Some(&text(kind)))
            .unwrap_or_else(|| panic!("a {kind} event: {sent:?}"));
        assert!(
            heard < answer,
            "the {kind} event comes before the write's answer: {sent:?}"
        );
    }
}

/// The unconfirmed count a `durability` answer or event carries.
fn unconfirmed_in(report: &Value) -> u64 {
    match field(report, "unconfirmed") {
        Some(Value::Unsigned(count)) => *count,
        other => panic!("not a count: {other:?}"),
    }
}

/// Sends `call` through `handle_in_order` while `between` writes a task in
/// `space` after the call ran and before its answer goes out; the messages
/// in order, and where the answer is among them.
fn with_a_write_between(
    bridge: &mut Bridge,
    call: &str,
    args: Value,
    space: &Value,
) -> (Vec<Value>, usize) {
    let db = bridge.db.clone().expect("an open database");
    let id = crate::SpaceId::from_str(super::as_text(space)).unwrap();
    crate::bridge::order::BETWEEN.with(|between| {
        *between.borrow_mut() = Some(Box::new(move || {
            let space = super::now(db.spaces().get(id)).unwrap();
            super::now(crate::sync::tests::beside::write(&space, "between"));
        }));
    });
    let sent: Vec<Value> = super::now(bridge.handle_in_order(&request(call, args)))
        .iter()
        .map(|bytes| cbor::decode(bytes).unwrap())
        .collect();
    let answer = sent
        .iter()
        .position(|message| field(message, "id") == Some(&Value::Unsigned(7)))
        .expect("the answer");
    (sent, answer)
}

/// A call whose answer is a report itself keeps the reports after its
/// answer (NOC-1098): when the report changes between the call's read and
/// its answer, the newer report still comes last, and the page keeps it.
#[test]
fn a_report_newer_than_a_reports_answer_comes_after_it() {
    let mut bridge = super::opened();
    let space = super::ok(&mut bridge, "spaces.create", map(&[]));
    let before = unconfirmed_in(&super::ok(&mut bridge, "durability", map(&[])));
    bridge.events().expect("an open database").take();

    let (sent, answer) = with_a_write_between(&mut bridge, "durability", map(&[]), &space);
    assert_eq!(unconfirmed_in(field(&sent[answer], "ok").unwrap()), before);
    let newer = sent
        .iter()
        .position(|message| {
            field(message, "event") == Some(&text("durability"))
                && unconfirmed_in(field(message, "durability").unwrap()) == before + 1
        })
        .unwrap_or_else(|| panic!("a durability event with the write: {sent:?}"));
    assert!(newer > answer, "the newer report comes last: {sent:?}");
}

/// A read takes no reports before its answer, which keeps a `find` as
/// cheap as before (NOC-1098): what changed meanwhile follows the answer.
#[test]
fn a_read_sends_what_changed_meanwhile_after_its_answer() {
    let mut bridge = super::opened();
    let space = super::ok(&mut bridge, "spaces.create", map(&[]));
    super::ok(&mut bridge, "durability", map(&[]));
    bridge.events().expect("an open database").take();

    let query = map(&[
        ("collection", text("tasks")),
        ("index", text("byPriority")),
        ("take", Value::Unsigned(1)),
    ]);
    let args = map(&[("space", space.clone()), ("query", query)]);
    let (sent, answer) = with_a_write_between(&mut bridge, "find", args, &space);
    let heard = sent
        .iter()
        .position(|message| field(message, "event") == Some(&text("durability")))
        .unwrap_or_else(|| panic!("a durability event: {sent:?}"));
    assert!(heard > answer, "after the find's answer: {sent:?}");
}

/// Each call the bridge counts as a read is one it answers: a name in the
/// list that is no call would never be sent, and a call it misspells
/// would send its reports before its answer for nothing (NOC-1098).
#[test]
fn every_call_counted_as_a_read_is_a_call() {
    let mut bridge = super::opened();
    for call in crate::bridge::order::READS {
        if *call == "open" || (*call == "richText.read" && !cfg!(ncdb_rich_text)) {
            continue;
        }
        let answer = super::send(&mut bridge, 7, call, map(&[]));
        let unknown = crate::texts::bridge::no_such_call(call);
        let message = field(&answer, "error").and_then(|error| field(error, "message"));
        assert_ne!(message, Some(&text(&unknown)), "{call} is no call");
    }
}
