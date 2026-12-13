//! What the TypeScript SDK reads of a database whose changes the relay
//! refused, through the bridge of a native host (nexus-flow NXS-475,
//! NOC-949): the `durability` call counts every refused change as
//! unconfirmed, with the time of the oldest (RFC 0006, "What the SDK
//! reports"), and `deleteDatabase` without `discardUnconfirmed` fails with
//! `invalidValue` and keeps the database (RFC 0009, "Deleting a
//! database"). Two setups: a relay that refuses every genesis with
//! `not_allowed`, and one that does not know the space and answers
//! `unknown_space`. A browser's worker answers both from the same core.

use std::time::{Duration, Instant};

use ncdb_core::cbor::Value;

use super::shared::{Dir, page};
use super::{field, map, ok, taken, text};
use crate::ErrorCode;
use crate::bridge::{Bridge, Databases};
use crate::sync::tests::fake::{FakeRelay, Trouble};

/// A count of a report.
fn count(report: &Value, name: &str) -> u64 {
    match field(report, name) {
        Some(Value::Unsigned(count)) => *count,
        other => panic!("a count {name}: {other:?}"),
    }
}

/// Writes one task into a new space of `session`.
fn write_task(session: &mut Bridge) {
    let space = ok(session, "spaces.create", map(&[]));
    ok(
        session,
        "write",
        map(&[
            ("space", space),
            (
                "ops",
                Value::Array(vec![map(&[
                    ("op", text("create")),
                    ("collection", text("tasks")),
                    ("values", map(&[("title", text("refused"))])),
                ])]),
            ),
        ]),
    );
}

/// Waits until the relay answered every change of `session`: the last
/// `sync` event reports refused changes, and `durability` counts as many
/// unconfirmed. A durability that left refused changes out would fall to
/// 0 instead, and the wait would time out. The number and the durability.
fn all_refused(session: &mut Bridge) -> (u64, Value) {
    let events = session.events().expect("an open database");
    let start = Instant::now();
    let mut refused = 0;
    loop {
        let durability = ok(session, "durability", map(&[]));
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the relay never refused every change: {refused} refused, {durability:?}"
        );
        refused = taken(&events)
            .iter()
            .filter(|event| field(event, "event") == Some(&text("sync")))
            .filter_map(|event| field(event, "status").map(|status| count(status, "refused")))
            .next_back()
            .unwrap_or(refused);
        if refused > 0 && count(&durability, "unconfirmed") == refused {
            return (refused, durability);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Opens the database `notes` in `dir` on a relay that refuses every
/// pushed change with `code`, writes a task, and checks what `durability`
/// and `deleteDatabase` answer once the relay refused.
fn kept(name: &str, code: &'static str) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let relay = runtime.block_on(FakeRelay::start(Trouble::RejectPush(code)));
    let dir = Dir::new(name);
    let databases = Databases::with_key_files(&dir.0);
    let mut session = databases.session();
    let mut args = page("notes");
    args.push(("relay", text(&relay.url())));
    ok(&mut session, "open", map(&args));
    write_task(&mut session);
    let (refused, durability) = all_refused(&mut session);
    assert!(refused >= 2, "the genesis and the write");
    assert!(
        matches!(
            field(&durability, "oldestUnconfirmedAt"),
            Some(Value::Unsigned(_))
        ),
        "the time of the oldest refused change: {durability:?}"
    );

    assert_eq!(ok(&mut session, "close", map(&[])), Value::Null);
    drop(session);
    let error = runtime
        .block_on(databases.delete("notes", false))
        .expect_err("a database with refused changes is kept");
    assert_eq!(error.code(), ErrorCode::InvalidValue, "{error}");
    assert!(error.to_string().contains("discard"), "{error}");
    assert!(dir.0.join("notes").join("nocentraldb.sqlite").exists());
    assert!(dir.0.join("notes.keys").exists());

    runtime.block_on(databases.delete("notes", true)).unwrap();
    assert!(!dir.0.join("notes").exists());
    assert!(!dir.0.join("notes.keys").exists());
}

#[test]
fn every_genesis_refused_with_not_allowed_stays_unconfirmed_and_keeps_the_database() {
    kept("refused-not-allowed", "not_allowed");
}

#[test]
fn every_change_refused_with_unknown_space_stays_unconfirmed_and_keeps_the_database() {
    kept("refused-unknown-space", "unknown_space");
}
