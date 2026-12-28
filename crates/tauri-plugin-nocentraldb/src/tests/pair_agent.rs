//! A page of a Tauri app pairs an agent into the spaces it names, each with
//! its role, as `db.account.pair({ kind: "agent", invitation, spaces })`
//! sends it through the plugin (RFC 0009, "Accounts and devices"; RFC 0020;
//! Carsten, 2026-12-13, NOC-929).

use nocentraldb::bridge::Databases;
use nocentraldb::bridge::cbor::Value;
use nocentraldb::{Db, OpenOptions};

use super::{Dir, Received, field, map, open_request, request, text};
use crate::host::Host;

/// The output of an SDK future that is ready at its first poll.
fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("an SDK call waited"),
    }
}

fn ok(answer: &Value) -> Value {
    field(answer, "ok")
        .unwrap_or_else(|| panic!("failed: {answer:?}"))
        .clone()
}

#[test]
fn a_page_pairs_an_agent_into_the_spaces_it_names_each_with_its_role() {
    let dir = Dir::new("pair-agent");
    let host = Host::new(Databases::with_key_files(&dir.0));
    let received = Received::default();
    let handle = host.open("main", "main", open_request("laptop"), received.sink());
    ok(&received.answer(1));
    let mut seq = 0;
    let mut call = |id: u64, name: &str, args: Value| {
        seq += 1;
        host.call("main", handle, seq, request(id, name, args))
            .unwrap();
        ok(&received.answer(id))
    };
    let project = call(2, "spaces.create", map(&[]));
    let notes = call(3, "spaces.create", map(&[]));
    let agent = now(Db::open(
        OpenOptions::new(super::LOCK).in_memory().pairing().agent(),
    ))
    .unwrap();
    let invitation = now(agent.invitation()).to_string();
    let spaces = Value::Array(vec![
        map(&[("space", project.clone())]),
        map(&[("space", notes.clone()), ("role", text("reader"))]),
    ]);
    let paired = call(
        4,
        "account.pair",
        map(&[
            ("kind", text("agent")),
            ("invitation", text(&invitation)),
            ("spaces", spaces),
        ]),
    );
    let Some(Value::Array(added)) = field(&paired, "added") else {
        panic!("added: {paired:?}")
    };
    let added: Vec<_> = added
        .iter()
        .map(|entry| {
            let notice = field(entry, "notice").unwrap();
            (
                field(entry, "space").unwrap().clone(),
                field(notice, "code").unwrap().clone(),
            )
        })
        .collect();
    assert_eq!(
        added,
        [
            (project.clone(), text("agentAdded")),
            (notes.clone(), text("agentAdded"))
        ]
    );
    for (id, space, role) in [(5, &project, "writer"), (6, &notes, "reader")] {
        let Value::Array(members) = call(id, "members.list", map(&[("space", space.clone())]))
        else {
            panic!("members")
        };
        let agent = members
            .iter()
            .find(|member| field(member, "kind") == Some(&text("agent")))
            .expect("the agent is a member");
        assert_eq!(field(agent, "role"), Some(&text(role)));
    }
}
