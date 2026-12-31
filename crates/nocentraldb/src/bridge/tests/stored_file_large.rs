//! An add above a browser's cache limit through the bridge (RFC 0022,
//! "Large files in a browser"; RFC 0009, "The cache limit in a browser";
//! NOC-1084). `files.addBegin` answers that the file is read twice; the
//! page sends it with `files.addPart`, then `files.addSecond`, then again
//! with `files.addPart`, and `files.add` answers the file once the relay
//! committed it. It reads `remote` on the writer, whose store holds no
//! copy, and another member saves it. A file that changed between the
//! readings, a database offline, a quota that refuses the commit, a put
//! that fails once, and an add the page gives up are each tried here. The
//! limit is set natively, as the bridge sets it in a browser.

use std::time::Duration;

use ncdb_core::cbor::{self, Value};

use super::{field, map, text};
use crate::bridge::{Bridge, asks};
use crate::db::lock as lock_inner;
use crate::members::{AddMember, Role};
use crate::sync::http_faults::{self, Mode};
use crate::sync::tests::support::{LocalRelay, eventually, now, open_with, synced};
use crate::{Db, File};

/// The cache limit of A's database here: 1 MiB.
const LIMIT: u64 = 1024 * 1024;

/// The bytes the page sends in one `files.addPart`, as the SDK does.
const PIECE: usize = 1024 * 1024;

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

/// A's database with the cache limit, adopted by a bridge, B's database,
/// and a space A created and shared with B as a writer.
async fn a_and_b(relay: &LocalRelay) -> (Bridge, Db, Value, crate::Space) {
    a_and_b_failing(relay, None).await
}

/// [`a_and_b`], with a put or an ask of an add going on failing for
/// `failing`, in the two minutes' place.
async fn a_and_b_failing(
    relay: &LocalRelay,
    failing: Option<Duration>,
) -> (Bridge, Db, Value, crate::Space) {
    let a = open_with(1, &relay.url(), &lock()).await;
    let b = open_with(2, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    now(space.members().add(&now(b.invitation()), writer)).unwrap();
    synced(&a).await;
    lock_inner(&a.inner).loads.cache_limit = Some(LIMIT);
    lock_inner(&a.inner).loads.push_test.large_add_failing = failing;
    let mut bridge = Bridge::new();
    let _ = bridge.adopt(a, asks::Asks::default());
    let id = Value::Text(space.id().to_string());
    (bridge, b, id, space)
}

/// The answer to `call`: its `ok`, or its `error`. A call that answers
/// `{"later": n}` is waited for, until its `fileLater` event came.
async fn call(bridge: &mut Bridge, call: &str, args: Value) -> Result<Value, Value> {
    let request = map(&[
        ("id", Value::Unsigned(1)),
        ("call", text(call)),
        ("args", args),
    ]);
    let answer = tokio::time::timeout(
        Duration::from_secs(5),
        bridge.handle(&cbor::encode(&request)),
    )
    .await
    .unwrap_or_else(|_| panic!("{call} held up the session"));
    let answer = cbor::decode(&answer).unwrap();
    let ok = match (field(&answer, "ok"), field(&answer, "error")) {
        (Some(ok), _) => ok.clone(),
        (None, Some(error)) => return Err(error.clone()),
        _ => panic!("{call}: {answer:?}"),
    };
    let Some(n) = field(&ok, "later").cloned() else {
        return Ok(ok);
    };
    let events = bridge.events().unwrap();
    let mut found = None;
    let start = std::time::Instant::now();
    while found.is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "{call} never ended"
        );
        for event in events.take() {
            let event = cbor::decode(&event).unwrap();
            if field(&event, "event") == Some(&text("fileLater"))
                && field(&event, "later") == Some(&n)
            {
                found = Some(event);
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let event = found.unwrap();
    match (field(&event, "ok"), field(&event, "error")) {
        (Some(ok), _) => Ok(ok.clone()),
        (None, Some(error)) => Err(error.clone()),
        _ => panic!("{call}: {event:?}"),
    }
}

fn code(error: &Value) -> Value {
    field(error, "code").cloned().unwrap_or(Value::Null)
}

/// Adds a file of `first.len()` bytes above the limit, as the SDK does: the
/// first reading gives `first`, the second `second`. Its file, or the
/// error of the call that failed.
async fn add_twice(
    bridge: &mut Bridge,
    space: &Value,
    first: &[u8],
    second: &[u8],
) -> Result<Value, Value> {
    let begun = call(
        bridge,
        "files.addBegin",
        map(&[
            ("space", space.clone()),
            ("size", Value::Unsigned(first.len() as u64)),
        ]),
    )
    .await?;
    assert_eq!(
        field(&begun, "passes"),
        Some(&Value::Unsigned(2)),
        "a file above the limit is read twice: {begun:?}"
    );
    let adding = field(&begun, "adding").unwrap().clone();
    let part = |bytes: &[u8]| {
        map(&[
            ("adding", adding.clone()),
            ("bytes", Value::Bytes(bytes.to_vec())),
        ])
    };
    for piece in first.chunks(PIECE) {
        call(bridge, "files.addPart", part(piece)).await?;
    }
    call(
        bridge,
        "files.addSecond",
        map(&[("adding", adding.clone())]),
    )
    .await?;
    for piece in second.chunks(PIECE) {
        call(bridge, "files.addPart", part(piece)).await?;
    }
    call(
        bridge,
        "files.add",
        map(&[
            ("space", space.clone()),
            ("adding", adding.clone()),
            ("name", text("big.bin")),
        ]),
    )
    .await
}

/// Writes `file` into a new task of A, and waits until B holds it; B's
/// copy of the file.
async fn written(
    bridge: &mut Bridge,
    space: &Value,
    b: &Db,
    shared: &crate::Space,
    file: Value,
) -> File {
    let create = map(&[
        ("op", text("create")),
        ("collection", text("tasks")),
        ("values", map(&[("original", file)])),
    ]);
    let wrote = call(
        bridge,
        "write",
        map(&[
            ("space", space.clone()),
            ("ops", Value::Array(vec![create])),
        ]),
    )
    .await
    .unwrap();
    let Some(Value::Array(ids)) = field(&wrote, "ids") else {
        panic!("{wrote:?}")
    };
    let Value::Text(task) = &ids[0] else {
        panic!("{wrote:?}")
    };
    let task: crate::ObjectId = task.parse().unwrap();
    eventually("B receives the task", || {
        now(b.spaces().get(shared.id()))
            .ok()
            .and_then(|s| now(s.get("tasks", task)).unwrap())
            .is_some()
    })
    .await;
    now(now(b.spaces().get(shared.id())).unwrap().get("tasks", task))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_above_the_cache_limit_goes_up_as_it_is_read_and_reads_remote_on_the_writer() {
    let relay = LocalRelay::server(None).await;
    let (mut bridge, b, space, shared) = a_and_b(&relay).await;
    // Three parts of 8 MiB, the last one short.
    let original = bytes(17 * 1024 * 1024);

    let file = add_twice(&mut bridge, &space, &original, &original)
        .await
        .unwrap();
    let on = map(&[("space", space.clone()), ("file", file.clone())]);
    let opened = call(&mut bridge, "files.open", on.clone()).await.unwrap();
    assert_eq!(field(&opened, "state"), Some(&text("remote")));
    let local = call(&mut bridge, "files.localSize", map(&[]))
        .await
        .unwrap();
    assert_eq!(local, Value::Unsigned(0), "no sealed copy on the writer");

    // B saves the file A wrote into a task.
    let theirs = written(&mut bridge, &space, &b, &shared, file).await;
    let mut saved = Vec::new();
    now(b.spaces().get(shared.id()))
        .unwrap()
        .files()
        .save(&theirs, &mut saved)
        .await
        .unwrap();
    assert!(saved == original, "B saves the bytes A added");
}

#[tokio::test(flavor = "multi_thread")]
async fn bytes_above_the_cache_limit_go_up_through_files_add_and_read_remote() {
    let relay = LocalRelay::server(None).await;
    let (mut bridge, _b, space, _shared) = a_and_b(&relay).await;
    let file = call(
        &mut bridge,
        "files.add",
        map(&[
            ("space", space.clone()),
            ("bytes", Value::Bytes(bytes(2 * LIMIT as usize))),
        ]),
    )
    .await
    .unwrap();
    let on = map(&[("space", space), ("file", file)]);
    let opened = call(&mut bridge, "files.open", on).await.unwrap();
    assert_eq!(field(&opened, "state"), Some(&text("remote")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_changed_between_the_readings_ends_the_add_and_its_changed_part_never_goes_up()
{
    let relay = LocalRelay::server(None).await;
    let (mut bridge, _b, space, _shared) = a_and_b(&relay).await;
    let original = bytes(17 * 1024 * 1024);
    let mut changed = original.clone();
    // A byte in the second part.
    changed[9 * 1024 * 1024] ^= 1;

    let error = add_twice(&mut bridge, &space, &original, &changed)
        .await
        .unwrap_err();
    assert_eq!(code(&error), text("invalidValue"), "{error:?}");
    let puts = http_faults::puts(relay.addr.port()).len()
        + http_faults::puts(relay.proxy.addr.port()).len();
    assert_eq!(puts, 1, "only the first part went up");
}

#[tokio::test(flavor = "multi_thread")]
async fn offline_an_add_above_the_cache_limit_is_refused_at_once_with_unavailable() {
    let relay = LocalRelay::start().await;
    let (mut bridge, _b, space, _shared) = a_and_b(&relay).await;
    call(&mut bridge, "sync.pause", map(&[])).await.unwrap();
    let error = call(
        &mut bridge,
        "files.addBegin",
        map(&[("space", space), ("size", Value::Unsigned(2 * LIMIT))]),
    )
    .await
    .unwrap_err();
    assert_eq!(code(&error), text("unavailable"), "{error:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_commit_the_relay_refuses_for_the_quota_is_file_quota() {
    let relay = LocalRelay::with_file_bytes(LIMIT).await;
    let (mut bridge, _b, space, _shared) = a_and_b(&relay).await;
    let original = bytes(2 * LIMIT as usize);
    let error = add_twice(&mut bridge, &space, &original, &original)
        .await
        .unwrap_err();
    assert_eq!(code(&error), text("fileQuota"), "{error:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_put_that_fails_is_put_again_and_the_add_goes_on() {
    let relay = LocalRelay::server(None).await;
    let (mut bridge, _b, space, _shared) = a_and_b(&relay).await;
    http_faults::set(relay.addr.port(), Mode::FailNext(1));
    http_faults::set(relay.proxy.addr.port(), Mode::FailNext(1));
    let original = bytes(2 * LIMIT as usize);
    let file = add_twice(&mut bridge, &space, &original, &original)
        .await
        .unwrap();
    let on = map(&[("space", space), ("file", file)]);
    let opened = call(&mut bridge, "files.open", on).await.unwrap();
    assert_eq!(field(&opened, "state"), Some(&text("remote")));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_add_the_page_gave_up_leaves_no_file_and_takes_no_more_parts() {
    let relay = LocalRelay::server(None).await;
    let (mut bridge, _b, space, _shared) = a_and_b(&relay).await;
    let begun = call(
        &mut bridge,
        "files.addBegin",
        map(&[
            ("space", space.clone()),
            ("size", Value::Unsigned(2 * LIMIT)),
        ]),
    )
    .await
    .unwrap();
    let adding = field(&begun, "adding").unwrap().clone();
    let part = map(&[
        ("adding", adding.clone()),
        ("bytes", Value::Bytes(bytes(PIECE))),
    ]);
    call(&mut bridge, "files.addPart", part.clone())
        .await
        .unwrap();
    // The tab closes, or the page gives up: the addition is dropped.
    call(
        &mut bridge,
        "files.addAbort",
        map(&[("adding", adding.clone())]),
    )
    .await
    .unwrap();
    assert!(call(&mut bridge, "files.addPart", part).await.is_err());
    let ended = call(
        &mut bridge,
        "files.add",
        map(&[("space", space), ("adding", adding)]),
    )
    .await;
    assert!(ended.is_err(), "nothing to write: {ended:?}");
    let local = call(&mut bridge, "files.localSize", map(&[]))
        .await
        .unwrap();
    assert_eq!(local, Value::Unsigned(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_add_in_a_space_the_relay_does_not_hold_yet_goes_up_once_its_genesis_did() {
    let relay = LocalRelay::server(None).await;
    let (mut bridge, _b, _space, _shared) = a_and_b(&relay).await;
    // A new space: the upload request may meet unknown_space until the
    // push sent its genesis; the add asks again, and goes through.
    let created = call(&mut bridge, "spaces.create", map(&[])).await.unwrap();
    let space = field(&created, "id").cloned().unwrap_or(created);
    let original = bytes(2 * LIMIT as usize);
    let started = std::time::Instant::now();
    let file = add_twice(&mut bridge, &space, &original, &original)
        .await
        .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "no wait without an end"
    );
    let on = map(&[("space", space), ("file", file)]);
    let opened = call(&mut bridge, "files.open", on).await.unwrap();
    assert_eq!(field(&opened, "state"), Some(&text("remote")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_break_shorter_than_the_failing_time_resumes_within_the_add() {
    let relay = LocalRelay::server(None).await;
    // The failing time is 6 s here, in the two minutes' place: a break of
    // 3 s, longer than five tries with the waits of the first ones, ends
    // in time. Every put fails, as on a laptop that changes its network,
    // then they go through.
    let (mut bridge, _b, space, _shared) =
        a_and_b_failing(&relay, Some(Duration::from_secs(6))).await;
    let ports = [relay.addr.port(), relay.proxy.addr.port()];
    for port in ports {
        http_faults::set(port, Mode::Fail);
    }
    let back = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(3)).await;
        for port in ports {
            http_faults::set(port, Mode::Pass);
        }
    });
    let original = bytes(2 * LIMIT as usize);
    let file = add_twice(&mut bridge, &space, &original, &original)
        .await
        .unwrap();
    back.await.unwrap();
    let on = map(&[("space", space), ("file", file)]);
    let opened = call(&mut bridge, "files.open", on).await.unwrap();
    assert_eq!(field(&opened, "state"), Some(&text("remote")));
}

#[tokio::test(flavor = "multi_thread")]
async fn files_add_naming_another_space_refuses_the_handle_of_a_large_add() {
    let relay = LocalRelay::server(None).await;
    let (mut bridge, _b, space, _shared) = a_and_b(&relay).await;
    let created = call(&mut bridge, "spaces.create", map(&[])).await.unwrap();
    let other = field(&created, "id").cloned().unwrap_or(created);
    let original = bytes(2 * LIMIT as usize);
    let begun = call(
        &mut bridge,
        "files.addBegin",
        map(&[
            ("space", space.clone()),
            ("size", Value::Unsigned(original.len() as u64)),
        ]),
    )
    .await
    .unwrap();
    let adding = field(&begun, "adding").unwrap().clone();
    let part = |bytes: &[u8]| {
        map(&[
            ("adding", adding.clone()),
            ("bytes", Value::Bytes(bytes.to_vec())),
        ])
    };
    for piece in original.chunks(PIECE) {
        call(&mut bridge, "files.addPart", part(piece))
            .await
            .unwrap();
    }
    call(
        &mut bridge,
        "files.addSecond",
        map(&[("adding", adding.clone())]),
    )
    .await
    .unwrap();
    for piece in original.chunks(PIECE) {
        call(&mut bridge, "files.addPart", part(piece))
            .await
            .unwrap();
    }
    let refused = call(
        &mut bridge,
        "files.add",
        map(&[("space", other), ("adding", adding.clone())]),
    )
    .await
    .unwrap_err();
    assert_eq!(code(&refused), text("invalidValue"), "{refused:?}");
    // The add is still there for its own space.
    let file = call(
        &mut bridge,
        "files.add",
        map(&[("space", space.clone()), ("adding", adding)]),
    )
    .await
    .unwrap();
    let on = map(&[("space", space), ("file", file)]);
    let opened = call(&mut bridge, "files.open", on).await.unwrap();
    assert_eq!(field(&opened, "state"), Some(&text("remote")));
}

/// A Tauri app runs the bridge's calls on a runtime that needs them `Send`
/// (crates/tauri-plugin-nocentraldb), an add above the cache limit among
/// them; this fails to compile when one is not.
#[test]
fn a_call_of_the_bridge_can_move_between_threads() {
    fn send<T: Send>(_: &T) {}
    let mut bridge = Bridge::new();
    let call = bridge.handle(&[]);
    send(&call);
}

#[tokio::test(flavor = "multi_thread")]
async fn puts_that_keep_failing_end_the_add_although_the_relay_answers() {
    let relay = LocalRelay::server(None).await;
    // The storage refuses every put, while the relay answers each ask for
    // fresh URLs: the add ends with unavailable once the put failed for
    // its time, 1 s here.
    let (mut bridge, _b, space, _shared) =
        a_and_b_failing(&relay, Some(Duration::from_secs(1))).await;
    for port in [relay.addr.port(), relay.proxy.addr.port()] {
        http_faults::set(port, Mode::Fail);
    }
    let original = bytes(2 * LIMIT as usize);
    let ended = tokio::time::timeout(
        Duration::from_secs(30),
        add_twice(&mut bridge, &space, &original, &original),
    )
    .await
    .expect("the add ends");
    assert_eq!(code(&ended.unwrap_err()), text("unavailable"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_put_that_fails_after_more_than_the_failing_time_is_put_again() {
    let relay = LocalRelay::server(None).await;
    let (mut bridge, _b, space, _shared) =
        a_and_b_failing(&relay, Some(Duration::from_secs(1))).await;
    // The first put takes 2 s, more than the failing time, then fails; the
    // next one goes through.
    let ports = [relay.addr.port(), relay.proxy.addr.port()];
    for port in ports {
        http_faults::set(port, Mode::Hold);
    }
    let fail = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        for port in ports {
            http_faults::set(port, Mode::FailNext(1));
        }
    });
    let original = bytes(2 * LIMIT as usize);
    let file = add_twice(&mut bridge, &space, &original, &original)
        .await
        .unwrap();
    fail.await.unwrap();
    let failed = ports
        .iter()
        .flat_map(|port| http_faults::puts(*port))
        .filter(|(_, went)| !went)
        .count();
    assert_eq!(failed, 1, "the held put failed once, and went up again");
    let on = map(&[("space", space), ("file", file)]);
    let opened = call(&mut bridge, "files.open", on).await.unwrap();
    assert_eq!(field(&opened, "state"), Some(&text("remote")));
}
