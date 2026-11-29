//! The bridge's replay of a page's outbox (RFC 0013, "When the page goes
//! away: the outbox"; NOC-655): `richText.replay` writes an edit a binding
//! had not written when its page went away, under the binding's client id
//! with its nonce, and only what the document does not hold yet. A client
//! id another writer holds, or one this member never leased for the
//! field, is not written. `richText.open` skips the client ids it is told
//! to avoid.

use ncdb_core::cbor::{Key, Value};

use super::fields::{op, write};
use super::rich_text::{
    apply, bytes, doc, open, pull, target, type_paragraph, unsigned, with_task, write_update, xml,
};
use super::{Bridge, code, field, map, ok};

/// `target` with `extra` entries.
fn with(mut args: Value, extra: &[(&str, Value)]) -> Value {
    if let Value::Map(entries) = &mut args {
        for (key, value) in extra {
            entries.insert(Key::Text((*key).into()), value.clone());
        }
    }
    args
}

fn replay(bridge: &mut Bridge, space: &Value, id: &Value, client: u64, update: Vec<u8>) -> Value {
    let args = with(
        target(space, id, "body"),
        &[
            ("client", Value::Unsigned(client)),
            ("update", Value::Bytes(update)),
        ],
    );
    ok(bridge, "richText.replay", args)
}

fn outcome(answer: &Value) -> &str {
    match field(answer, "outcome") {
        Some(Value::Text(text)) => text,
        other => panic!("outcome: {other:?}"),
    }
}

fn close(bridge: &mut Bridge, lease: u64) {
    ok(
        bridge,
        "richText.close",
        map(&[("lease", Value::Unsigned(lease))]),
    );
}

/// What a fresh document reads of the field.
fn shown(bridge: &mut Bridge, space: &Value, id: &Value) -> String {
    let reader = open(bridge, space, id, "body");
    let fresh = doc(1);
    apply(&fresh, &bytes(&reader, "state"));
    close(bridge, unsigned(&reader, "lease"));
    xml(&fresh)
}

#[test]
fn a_replay_writes_an_unwritten_edit_under_its_client_id() {
    let (mut bridge, space, id) = with_task();
    let gone = open(&mut bridge, &space, &id, "body");
    let client = unsigned(&gone, "client");
    let editor = doc(client);
    let unwritten = type_paragraph(&editor, "Typed just before");
    close(&mut bridge, unsigned(&gone, "lease"));

    let answer = replay(&mut bridge, &space, &id, client, unwritten);
    assert_eq!(outcome(&answer), "written");
    assert!(field(&answer, "change").is_some(), "{answer:?}");
    assert_eq!(shown(&mut bridge, &space, &id), "Typed just before");
    // The client id is free again, at the clock the replay reached.
    let again = open(&mut bridge, &space, &id, "body");
    assert_eq!(unsigned(&again, "client"), client);
    assert!(unsigned(&again, "clock") > 0);
}

#[test]
fn a_replay_of_what_the_document_holds_writes_no_change() {
    let (mut bridge, space, id) = with_task();
    let mine = open(&mut bridge, &space, &id, "body");
    let (lease, client) = (unsigned(&mine, "lease"), unsigned(&mine, "client"));
    let editor = doc(client);
    let update = type_paragraph(&editor, "Written");
    write_update(&mut bridge, lease, update.clone());
    close(&mut bridge, lease);

    let answer = replay(&mut bridge, &space, &id, client, update);
    assert_eq!(outcome(&answer), "written");
    assert_eq!(field(&answer, "change"), None);
    assert_eq!(shown(&mut bridge, &space, &id), "Written");
}

#[test]
fn a_replay_whose_client_id_an_open_binding_holds_is_not_written() {
    let (mut bridge, space, id) = with_task();
    let holder = open(&mut bridge, &space, &id, "body");
    let client = unsigned(&holder, "client");
    let other = doc(client);
    let update = type_paragraph(&other, "Under a taken id");
    let answer = replay(&mut bridge, &space, &id, client, update);
    assert_eq!(outcome(&answer), "clientIdTaken");
    let fresh = doc(1);
    apply(
        &fresh,
        &pull(&mut bridge, unsigned(&holder, "lease"), vec![0]),
    );
    assert_eq!(xml(&fresh), "", "nothing was written");
}

#[test]
fn a_replay_under_a_client_id_never_leased_or_of_no_update_is_unreadable() {
    let (mut bridge, space, id) = with_task();
    let stranger = doc(4242);
    let update = type_paragraph(&stranger, "Never leased");
    let answer = replay(&mut bridge, &space, &id, 4242, update);
    assert_eq!(outcome(&answer), "unreadable");

    let gone = open(&mut bridge, &space, &id, "body");
    let client = unsigned(&gone, "client");
    close(&mut bridge, unsigned(&gone, "lease"));
    let answer = replay(&mut bridge, &space, &id, client, vec![0xff, 0x01, 0x02]);
    assert_eq!(outcome(&answer), "unreadable");
    assert_eq!(shown(&mut bridge, &space, &id), "");
}

#[test]
fn a_replay_in_a_space_the_member_does_not_hold_is_refused() {
    let (mut bridge, _space, id) = with_task();
    let absent = Value::Text("0123456789abcdef0123456789abcdef".into());
    let args = with(
        target(&absent, &id, "body"),
        &[
            ("client", Value::Unsigned(1)),
            ("update", Value::Bytes(vec![0])),
        ],
    );
    assert_eq!(code(&mut bridge, "richText.replay", args), "notFound");
}

#[test]
fn open_skips_the_client_ids_it_is_told_to_avoid() {
    let (mut bridge, space, id) = with_task();
    let waiting = open(&mut bridge, &space, &id, "body");
    let client = unsigned(&waiting, "client");
    close(&mut bridge, unsigned(&waiting, "lease"));
    let args = with(
        target(&space, &id, "body"),
        &[("avoid", Value::Array(vec![Value::Unsigned(client)]))],
    );
    let next = ok(&mut bridge, "richText.open", args);
    assert_ne!(unsigned(&next, "client"), client);
}

#[test]
fn an_agents_first_edit_skips_the_client_ids_it_is_told_to_avoid() {
    let (mut bridge, space, id) = with_task();
    let waiting = open(&mut bridge, &space, &id, "body");
    let client = unsigned(&waiting, "client");
    close(&mut bridge, unsigned(&waiting, "lease"));

    let read = ok(&mut bridge, "richText.read", target(&space, &id, "body"));
    let version = field(&read, "version").expect("a version").clone();
    let edit = map(&[(
        "$edit",
        map(&[
            ("version", version),
            (
                "edits",
                Value::Array(vec![map(&[("append", Value::Text("Agent".into()))])]),
            ),
            ("avoid", Value::Array(vec![Value::Unsigned(client)])),
        ]),
    )]);
    let values = map(&[("body", edit)]);
    write(
        &mut bridge,
        &space,
        vec![op("update", "tasks", Some(&id), values)],
    );
    let asked = with(
        target(&space, &id, "body"),
        &[("client", Value::Unsigned(client))],
    );
    let again = ok(&mut bridge, "richText.open", asked);
    assert_eq!(
        unsigned(&again, "client"),
        client,
        "the agent took another id"
    );
}

#[test]
fn open_answers_the_member_and_a_replay_of_another_members_entry_is_unreadable() {
    let (mut bridge, space, id) = with_task();
    let gone = open(&mut bridge, &space, &id, "body");
    let member = match field(&gone, "member") {
        Some(Value::Text(member)) => member.clone(),
        other => panic!("member: {other:?}"),
    };
    assert_eq!(member.len(), 64);
    let client = unsigned(&gone, "client");
    let unwritten = type_paragraph(&doc(client), "Typed by another member");
    close(&mut bridge, unsigned(&gone, "lease"));
    let args = with(
        target(&space, &id, "body"),
        &[
            ("client", Value::Unsigned(client)),
            ("update", Value::Bytes(unwritten)),
            ("member", Value::Text("ab".repeat(32))),
        ],
    );
    let answer = ok(&mut bridge, "richText.replay", args);
    assert_eq!(outcome(&answer), "unreadable");
    assert_eq!(shown(&mut bridge, &space, &id), "");
}
