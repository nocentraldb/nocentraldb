//! Saving a stored file that is not local through the bridge (RFC 0009,
//! "Files"; RFC 0022, "On a member"; NOC-853, part 1): `files.saveOpen`
//! answers a reader whose `files.readerNext` hands out the file as it
//! downloads, each chunk checked before it is handed out, and never keeps
//! it on the device. A download that cannot start or breaks fails the
//! next `files.readerNext` with `unavailable`.

use std::time::Duration;

use ncdb_core::cbor::{self, Value};

use super::{field, map, text};
use crate::bridge::{Bridge, asks};
use crate::sync::tests::support::{LocalRelay, eventually, open_with};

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

fn bytes(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

/// The answer to `call`, which may wait, as `{"ok": ...}` or `{"error":
/// ...}`.
async fn answer(bridge: &mut Bridge, call: &str, args: Value) -> Value {
    let request = map(&[
        ("id", Value::Unsigned(1)),
        ("call", text(call)),
        ("args", args),
    ]);
    let answer = tokio::time::timeout(
        Duration::from_secs(20),
        bridge.handle(&cbor::encode(&request)),
    )
    .await
    .unwrap_or_else(|_| panic!("{call} took too long"));
    let answer = cbor::decode(&answer).unwrap();
    // A call that waits answers {"later": n}; its result comes as an event.
    let Some(n) = field(&answer, "ok")
        .and_then(|ok| field(ok, "later"))
        .cloned()
    else {
        return answer;
    };
    let events = bridge.events().unwrap();
    let mut found = None;
    eventually("the later result", || {
        for event in events.take() {
            let event = cbor::decode(&event).unwrap();
            if field(&event, "event") == Some(&text("fileLater"))
                && field(&event, "later") == Some(&n)
            {
                found = Some(event);
            }
        }
        found.is_some()
    })
    .await;
    found.unwrap()
}

async fn ok(bridge: &mut Bridge, call: &str, args: Value) -> Value {
    let answer = answer(bridge, call, args).await;
    field(&answer, "ok")
        .unwrap_or_else(|| {
            panic!(
                "{call} failed: {:?}",
                field(&answer, "error")
                    .map(|e| (field(e, "code").cloned(), field(e, "message").cloned()))
            )
        })
        .clone()
}

/// A bridge on a database that syncs with `relay`, with a file of `len`
/// bytes in a task, committed at the relay and released here: the space
/// and the file.
async fn released(relay: &LocalRelay, len: usize) -> (Bridge, Value, Value) {
    let db = open_with(1, &relay.url(), &lock()).await;
    let mut bridge = Bridge::new();
    let _ = bridge.adopt(db, asks::Asks::default());
    let space = ok(&mut bridge, "spaces.create", map(&[])).await;
    let file = ok(
        &mut bridge,
        "files.add",
        map(&[
            ("space", space.clone()),
            ("bytes", Value::Bytes(bytes(len))),
        ]),
    )
    .await;
    let create = map(&[
        ("op", text("create")),
        ("collection", text("tasks")),
        ("values", map(&[("original", file.clone())])),
    ]);
    ok(
        &mut bridge,
        "write",
        map(&[
            ("space", space.clone()),
            ("ops", Value::Array(vec![create])),
        ]),
    )
    .await;
    let db = bridge.db.clone().unwrap();
    let id: crate::id::SpaceId = super::as_text(&space).parse().unwrap();
    eventually("the file is committed", || {
        let space = super::now(db.spaces().get(id)).unwrap();
        space.status().current().files_waiting == 0
    })
    .await;
    let on = map(&[("space", space.clone()), ("file", file.clone())]);
    assert_eq!(ok(&mut bridge, "files.release", on).await, Value::Null);
    (bridge, space, file)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_file_that_is_not_local_is_handed_out_as_it_downloads_and_not_kept() {
    let relay = LocalRelay::start().await;
    let (mut bridge, space, file) = released(&relay, 300_000).await;
    let on = map(&[("space", space.clone()), ("file", file.clone())]);
    assert_eq!(
        field(&ok(&mut bridge, "files.open", on.clone()).await, "state"),
        Some(&text("remote"))
    );
    let reader = ok(&mut bridge, "files.saveOpen", on.clone()).await;
    let mut saved = Vec::new();
    loop {
        let next = map(&[("reader", reader.clone()), ("max", Value::Unsigned(50_000))]);
        match ok(&mut bridge, "files.readerNext", next).await {
            Value::Bytes(chunk) => {
                assert!(chunk.len() <= 50_000);
                saved.extend(chunk);
            }
            Value::Null => break,
            other => panic!("bytes or null: {other:?}"),
        }
    }
    assert_eq!(saved, bytes(300_000));
    assert_eq!(
        field(&ok(&mut bridge, "files.open", on).await, "state"),
        Some(&text("remote")),
        "a saved file is not kept"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_without_a_connection_fails_with_unavailable() {
    let relay = LocalRelay::start().await;
    let (mut bridge, space, file) = released(&relay, 3_000).await;
    ok(&mut bridge, "sync.pause", map(&[])).await;
    let on = map(&[("space", space), ("file", file)]);
    let reader = ok(&mut bridge, "files.saveOpen", on).await;
    let failed = answer(&mut bridge, "files.readerNext", map(&[("reader", reader)])).await;
    let error = field(&failed, "error").unwrap_or_else(|| panic!("{failed:?}"));
    assert_eq!(field(error, "code"), Some(&text("unavailable")));
}
