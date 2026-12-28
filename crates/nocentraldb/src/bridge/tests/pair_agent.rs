//! Pairing an agent into the spaces the person chose through the bridge,
//! as the browser's and the Tauri plugin's `db.account.pair`,
//! `pairThroughRelay` and `accept(answers, { spaces })` reach it (RFC 0009,
//! "Accounts and devices"; RFC 0019, "In the SDK"; Carsten, 2026-12-13,
//! NOC-929): `spaces` is `[{"space": id, "role"?: text}]`, a role left out
//! making the agent a writer, and `added` holds one `agentAdded` notice
//! per space.

use std::time::{Duration, Instant};

use ncdb_core::cbor::Value;

use super::pairing_mailbox::{later, listed, runtime};
use super::{Bridge, LOCK, field, map, ok, opened, send, text};
use crate::db::{Db, OpenOptions};
use crate::sync::tests::support::{self, LocalRelay};

/// `spaces` as the bridge takes it: each space id, with its role if given.
fn spaces(chosen: &[(&Value, Option<&str>)]) -> Value {
    Value::Array(
        chosen
            .iter()
            .map(|(space, role)| {
                let mut entry = vec![("space", (*space).clone())];
                if let Some(role) = role {
                    entry.push(("role", text(role)));
                }
                map(&entry)
            })
            .collect(),
    )
}

/// The `[space, notice code]` of each entry of `added` in `answer`.
fn added(answer: &Value) -> Vec<(Value, Value)> {
    let Some(Value::Array(added)) = field(answer, "added") else {
        panic!("added: {answer:?}")
    };
    added
        .iter()
        .map(|entry| {
            let notice = field(entry, "notice").expect("a notice");
            (
                field(entry, "space").unwrap().clone(),
                field(notice, "code").unwrap().clone(),
            )
        })
        .collect()
}

/// The role of the one agent among the members of `space`, if any.
fn agent_role(bridge: &mut Bridge, space: &Value) -> Option<Value> {
    let Value::Array(members) = ok(bridge, "members.list", map(&[("space", space.clone())])) else {
        panic!("members")
    };
    members
        .iter()
        .find(|member| field(member, "kind") == Some(&text("agent")))
        .map(|member| field(member, "role").unwrap().clone())
}

/// The invitation's text of a Rust agent waiting to be paired, as the
/// person scans it: the bridge opens no agent.
fn agent_invitation() -> Value {
    let agent = support::now(Db::open(
        OpenOptions::new(LOCK).in_memory().pairing().agent(),
    ))
    .unwrap();
    text(&support::now(agent.invitation()).to_string())
}

#[test]
fn an_agent_paired_through_the_bridge_joins_each_space_with_its_role_a_writer_when_left_out() {
    let mut laptop = opened();
    let project = ok(&mut laptop, "spaces.create", map(&[]));
    let notes = ok(&mut laptop, "spaces.create", map(&[]));
    let paired = ok(
        &mut laptop,
        "account.pair",
        map(&[
            ("kind", text("agent")),
            ("invitation", agent_invitation()),
            (
                "spaces",
                spaces(&[(&project, None), (&notes, Some("reader"))]),
            ),
        ]),
    );
    assert_eq!(
        added(&paired),
        [
            (project.clone(), text("agentAdded")),
            (notes.clone(), text("agentAdded"))
        ]
    );
    assert_eq!(field(&paired, "askAdmins"), Some(&Value::Array(vec![])));
    assert_eq!(agent_role(&mut laptop, &project), Some(text("writer")));
    assert_eq!(agent_role(&mut laptop, &notes), Some(text("reader")));
}

/// The error code `account.pair` answers for `args`.
fn refused(bridge: &mut Bridge, args: Value) -> Value {
    let answer = send(bridge, 9, "account.pair", args);
    let error = field(&answer, "error").unwrap_or_else(|| panic!("an error: {answer:?}"));
    field(error, "code").unwrap().clone()
}

#[test]
fn a_device_with_spaces_or_spaces_that_do_not_read_are_invalid_and_add_nothing() {
    let mut laptop = opened();
    let project = ok(&mut laptop, "spaces.create", map(&[]));
    let (mut phone, _) = {
        let mut bridge = Bridge::new();
        let answer = send(
            &mut bridge,
            1,
            "open",
            map(&[
                ("lock", text(LOCK)),
                ("inMemory", Value::Bool(true)),
                ("pairing", Value::Bool(true)),
            ]),
        );
        (bridge, answer)
    };
    let phone_invitation = field(&ok(&mut phone, "invitation", map(&[])), "text")
        .unwrap()
        .clone();
    let device = map(&[
        ("kind", text("device")),
        ("invitation", phone_invitation),
        ("spaces", spaces(&[(&project, None)])),
    ]);
    assert_eq!(refused(&mut laptop, device), text("invalidValue"));
    for chosen in [
        spaces(&[(&project, Some("owner"))]),
        Value::Array(vec![map(&[("role", text("writer"))])]),
        Value::Array(vec![text("not an entry")]),
        text("not a list"),
    ] {
        let agent = map(&[
            ("kind", text("agent")),
            ("invitation", agent_invitation()),
            ("spaces", chosen),
        ]);
        assert_eq!(refused(&mut laptop, agent), text("invalidValue"));
    }
    assert_eq!(agent_role(&mut laptop, &project), None);
}

/// The laptop through the bridge, of the simulated account, with one app
/// space the relay holds; the space's id.
fn laptop(runtime: &tokio::runtime::Runtime, relay: &LocalRelay) -> (Bridge, Value, String) {
    let db = runtime.block_on(support::open(1, &relay.url()));
    let project = support::now(db.spaces().create()).unwrap();
    runtime.block_on(support::synced(&db));
    let identity = db.account().identity().unwrap();
    let mut laptop = Bridge::new();
    laptop.adopt(db, super::super::asks::Asks::default());
    (laptop, text(&project.id().to_string()), identity)
}

/// A Rust agent waiting to be paired, syncing with `relay`.
fn agent(runtime: &tokio::runtime::Runtime, relay: &LocalRelay) -> Db {
    runtime
        .block_on(Db::open(
            OpenOptions::new(LOCK)
                .in_memory()
                .relay(&relay.url())
                .pairing()
                .agent(),
        ))
        .unwrap()
}

#[test]
fn an_agent_paired_with_one_scan_through_the_bridge_joins_the_chosen_space() {
    let runtime = runtime();
    let relay = runtime.block_on(LocalRelay::server(None));
    let (mut laptop, project, identity) = laptop(&runtime, &relay);
    let agent = agent(&runtime, &relay);
    let wait = runtime
        .block_on(agent.account().wait_for_pairing(&identity))
        .unwrap();
    let scanned = text(&support::now(agent.invitation()).to_string());
    let sent = ok(
        &mut laptop,
        "account.pairThroughRelay",
        map(&[
            ("kind", text("agent")),
            ("invitation", scanned),
            ("spaces", spaces(&[(&project, Some("reader"))])),
        ]),
    );
    let sent = later(&laptop, &sent, &mut Vec::new()).unwrap();
    assert_eq!(added(&sent), [(project.clone(), text("agentAdded"))]);
    assert_eq!(agent_role(&mut laptop, &project), Some(text("reader")));
    runtime.block_on(wait.completed()).unwrap();
}

#[test]
fn an_agent_accepted_through_the_bridge_with_the_typed_words_joins_the_chosen_space() {
    let runtime = runtime();
    let relay = runtime.block_on(LocalRelay::server(None));
    let (mut laptop, project, identity) = laptop(&runtime, &relay);
    ok(&mut laptop, "account.followPairingRequests", map(&[]));
    let agent = agent(&runtime, &relay);
    let start = Instant::now();
    let request = loop {
        match runtime.block_on(agent.account().request_pairing(&identity)) {
            Ok(request) => break request,
            Err(_) if start.elapsed() < Duration::from_secs(20) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => panic!("{error:?}"),
        }
    };
    let mut seen = Vec::new();
    let shown = listed(&laptop, 1, &mut seen);
    assert_eq!(field(&shown[0], "kind"), Some(&text("agent")));
    let id = field(&shown[0], "request").unwrap().clone();
    let drawn = ok(
        &mut laptop,
        "account.challengePairing",
        map(&[("request", id.clone())]),
    );
    later(&laptop, &drawn, &mut seen).unwrap();
    let words = runtime.block_on(request.challenged()).unwrap().words();
    let accepted = ok(
        &mut laptop,
        "account.acceptPairing",
        map(&[
            ("request", id),
            (
                "answers",
                Value::Array(vec![text(words[0]), text(words[1])]),
            ),
            ("spaces", spaces(&[(&project, None)])),
        ]),
    );
    let accepted = later(&laptop, &accepted, &mut seen).unwrap();
    assert_eq!(added(&accepted), [(project.clone(), text("agentAdded"))]);
    assert_eq!(agent_role(&mut laptop, &project), Some(text("writer")));
    runtime.block_on(request.completed()).unwrap();
}
