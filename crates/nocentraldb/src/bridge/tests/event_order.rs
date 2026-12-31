//! The order of answers and events the page sees (NOC-1102): a change the
//! database folded before a call reaches the page before that call's
//! answer, so `spaces.list` or `find` never knows a removal that the
//! page's `spaces` listener has not heard of yet. The Tauri plugin's host
//! sends what `Bridge::handle_in_order` gives, in that order.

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
