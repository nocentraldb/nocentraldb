//! Stored-file calls that wait for the network do not hold up the session
//! (NOC-853, part 1; pm, 2026-12-29). The bridge answers one call at a
//! time, so `files.keep`, and the next chunk of a save that is not ready,
//! answer `{"later": n}` at once and run on their own; the result follows
//! as the event `{"event": "fileLater", "later": n, "ok": value}` or `{...,
//! "error": {...}}`. Meanwhile every other call answers. Closing the
//! database ends what still runs and lets go of the database, and closing
//! a save's reader stops its download.

use std::sync::Arc;
use std::time::Duration;

use ncdb_core::cbor::{self, Value};

use super::{field, map, text};
use crate::bridge::{Bridge, asks};
use crate::members::{AddMember, Role};
use crate::sync::tests::support::{LocalRelay, eventually, now, open_with, synced};
use crate::{Db, FileMeta};

fn lock() -> String {
    let lock = crate::sync::tests::support::LOCK.replacen(
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "original": { "rule": 1, "since": 1, "type": "ncdb/file" },"#,
        1,
    );
    assert!(lock.contains(r#""original""#));
    lock
}

/// The answer to `call`, which must come at once.
async fn answer(bridge: &mut Bridge, call: &str, args: Value) -> Value {
    let request = map(&[
        ("id", Value::Unsigned(1)),
        ("call", text(call)),
        ("args", args),
    ]);
    let answer = tokio::time::timeout(
        Duration::from_secs(2),
        bridge.handle(&cbor::encode(&request)),
    )
    .await
    .unwrap_or_else(|_| panic!("{call} held up the session"));
    cbor::decode(&answer).unwrap()
}

async fn ok(bridge: &mut Bridge, call: &str, args: Value) -> Value {
    let answer = answer(bridge, call, args).await;
    field(&answer, "ok")
        .unwrap_or_else(|| panic!("{call} failed: {answer:?}"))
        .clone()
}

/// A file A wrote into a task and the relay committed, received by B,
/// whose sync is paused: B's bridge, the space and the file as B's bridge
/// gives it out, and a handle on B's database.
async fn remote_on_paused_b(relay: &LocalRelay) -> (Bridge, Value, Value, Value, Db) {
    let a = open_with(1, &relay.url(), &lock()).await;
    let b = open_with(2, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    now(space.members().add(&now(b.invitation()), writer)).unwrap();
    synced(&a).await;
    let file = now(space
        .files()
        .add(std::io::Cursor::new(vec![5; 50_000]), FileMeta::new(50_000)))
    .unwrap();
    let task = now(space.create("tasks", [("original", crate::value::Value::from(file))]))
        .unwrap()
        .ids[0];
    eventually("B receives the task", || {
        now(b.spaces().get(space.id()))
            .ok()
            .and_then(|s| now(s.get("tasks", task)).unwrap())
            .is_some()
    })
    .await;
    now(b.sync().pause());
    let handle = b.clone();
    let mut bridge = Bridge::new();
    let _ = bridge.adopt(b, asks::Asks::default());
    let space = Value::Text(space.id().to_string());
    let read = ok(
        &mut bridge,
        "get",
        map(&[
            ("space", space.clone()),
            ("collection", text("tasks")),
            ("id", Value::Text(task.to_string())),
        ]),
    )
    .await;
    let file = field(field(&read, "fields").unwrap(), "original")
        .unwrap()
        .clone();
    (bridge, space, file, Value::Text(task.to_string()), handle)
}

/// The `fileLater` event for `n`, once it came.
async fn later(bridge: &Bridge, n: &Value) -> Value {
    let events = bridge.events().unwrap();
    let mut found = None;
    eventually("the later result", || {
        for event in events.take() {
            let event = cbor::decode(&event).unwrap();
            if field(&event, "event") == Some(&text("fileLater"))
                && field(&event, "later") == Some(n)
            {
                found = Some(event);
            }
        }
        found.is_some()
    })
    .await;
    found.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_keep_that_waits_answers_later_and_other_calls_go_on() {
    let relay = LocalRelay::start().await;
    let (mut bridge, space, file, task, _b) = remote_on_paused_b(&relay).await;
    let on = map(&[("space", space.clone()), ("file", file.clone())]);
    let kept = ok(&mut bridge, "files.keep", on.clone()).await;
    let n = field(&kept, "later").expect("keep answers later").clone();

    // A write and a get answer while the keep waits.
    let update = map(&[
        ("op", text("update")),
        ("collection", text("tasks")),
        ("id", task.clone()),
        ("values", map(&[("title", text("still here"))])),
    ]);
    ok(
        &mut bridge,
        "write",
        map(&[
            ("space", space.clone()),
            ("ops", Value::Array(vec![update])),
        ]),
    )
    .await;
    ok(
        &mut bridge,
        "get",
        map(&[
            ("space", space.clone()),
            ("collection", text("tasks")),
            ("id", task),
        ]),
    )
    .await;

    // Back online, the keep finishes and says so.
    ok(&mut bridge, "sync.resume", map(&[])).await;
    let done = later(&bridge, &n).await;
    assert_eq!(field(&done, "ok"), Some(&Value::Null), "{done:?}");
    assert_eq!(
        field(&ok(&mut bridge, "files.open", on).await, "state"),
        Some(&text("here"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_whose_next_chunk_waits_answers_later_and_other_calls_go_on() {
    let relay = LocalRelay::start().await;
    let (mut bridge, space, file, task, _b) = remote_on_paused_b(&relay).await;
    let on = map(&[("space", space.clone()), ("file", file)]);
    let reader = ok(&mut bridge, "files.saveOpen", on).await;
    let next = ok(&mut bridge, "files.readerNext", map(&[("reader", reader)])).await;
    let n = field(&next, "later")
        .expect("a chunk not ready answers later")
        .clone();
    ok(
        &mut bridge,
        "get",
        map(&[
            ("space", space),
            ("collection", text("tasks")),
            ("id", task),
        ]),
    )
    .await;
    // Offline, the save fails with unavailable, as a later result.
    let failed = later(&bridge, &n).await;
    let error = field(&failed, "error").unwrap_or_else(|| panic!("{failed:?}"));
    assert_eq!(field(error, "code"), Some(&text("unavailable")));
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_with_a_keep_open_lets_go_of_the_database() {
    let relay = LocalRelay::start().await;
    let (mut bridge, space, file, _task, b) = remote_on_paused_b(&relay).await;
    let inner = Arc::downgrade(&b.inner);
    drop(b);
    let on = map(&[("space", space), ("file", file)]);
    let kept = ok(&mut bridge, "files.keep", on).await;
    assert!(field(&kept, "later").is_some());
    ok(&mut bridge, "close", map(&[])).await;
    eventually("the database is let go", || inner.strong_count() == 0).await;
}
