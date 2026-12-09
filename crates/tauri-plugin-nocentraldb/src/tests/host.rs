//! The sessions of the app's pages (RFC 0020, "State in the core" and
//! "Calls, events and subscriptions over Tauri's IPC").

use std::future::Future;
use std::time::{Duration, Instant};

use nocentraldb::bridge::Databases;
use nocentraldb::bridge::cbor::Value;

use super::{Dir, Received, field, map, open_request, request, text};
use crate::host::{HOLD, Host, Refused};

fn host(dir: &Dir) -> Host {
    Host::new(Databases::with_key_files(&dir.0))
}

/// Opens a session of `webview` in `window` and waits for its answer.
fn opened(host: &Host, webview: &str, window: &str, name: &str) -> (u64, Received) {
    let received = Received::default();
    let handle = host.open(webview, window, open_request(name), received.sink());
    let answer = received.answer(1);
    assert!(field(&answer, "ok").is_some(), "{answer:?}");
    (handle, received)
}

fn ok(answer: &Value) -> &Value {
    field(answer, "ok").unwrap_or_else(|| panic!("failed: {answer:?}"))
}

#[test]
fn open_answers_through_the_channel() {
    let dir = Dir::new("open");
    let host = host(&dir);
    let (_, received) = opened(&host, "main", "main", "notes");
    let first = &received.all()[0];
    assert!(field(ok(first), "sync").is_some(), "{first:?}");
}

#[test]
fn a_page_of_another_release_is_refused_through_the_channel() {
    let dir = Dir::new("version");
    let host = host(&dir);
    let received = Received::default();
    let open = request(
        1,
        "open",
        map(&[
            ("lock", text(super::LOCK)),
            ("name", text("notes")),
            ("version", text("0.0.1")),
        ]),
    );
    host.open("main", "main", open, received.sink());
    let answer = received.answer(1);
    let error = field(&answer, "error").expect("refused");
    assert_eq!(field(error, "code"), Some(&text("invalidValue")));
}

#[test]
fn calls_are_answered_in_the_order_the_page_sent_them() {
    let dir = Dir::new("order");
    let host = host(&dir);
    let (handle, received) = opened(&host, "main", "main", "notes");
    // The page's third call arrives first, then the second.
    host.call("main", handle, 2, request(3, "spaces.list", map(&[])))
        .unwrap();
    host.call("main", handle, 1, request(2, "spaces.create", map(&[])))
        .unwrap();
    let list = received.answer(3);
    let Value::Array(spaces) = ok(&list) else {
        panic!("{list:?}")
    };
    assert_eq!(
        spaces.len(),
        1,
        "the list was read before the create: {list:?}"
    );
}

#[test]
fn a_fold_event_follows_the_answer_of_the_write_that_caused_it() {
    let dir = Dir::new("events");
    let host = host(&dir);
    let (handle, received) = opened(&host, "main", "main", "notes");
    host.call("main", handle, 1, request(2, "spaces.create", map(&[])))
        .unwrap();
    let space = ok(&received.answer(2)).clone();
    let ops = Value::Array(vec![map(&[
        ("op", text("create")),
        ("collection", text("tasks")),
        ("values", map(&[("title", text("one"))])),
    ])]);
    host.call(
        "main",
        handle,
        2,
        request(3, "write", map(&[("space", space), ("ops", ops)])),
    )
    .unwrap();
    let all = received.until(|all| all.iter().any(folds_tasks));
    let answer = all
        .iter()
        .position(|v| field(v, "id") == Some(&Value::Unsigned(3)))
        .expect("the write's answer");
    let folded = all.iter().position(folds_tasks).unwrap();
    assert!(answer < folded, "{all:?}");
}

/// Whether `message` is a `folded` event of the collection `tasks`.
fn folds_tasks(message: &Value) -> bool {
    let Some(Value::Array(folds)) = field(message, "folds") else {
        return false;
    };
    folds.iter().any(|fold| {
        matches!(field(fold, "collections"), Some(Value::Array(names)) if names.contains(&text("tasks")))
    })
}

#[test]
fn another_page_cannot_drive_a_session() {
    let dir = Dir::new("other-page");
    let host = host(&dir);
    let (handle, _) = opened(&host, "main", "main", "notes");
    let call = request(2, "spaces.list", map(&[]));
    assert_eq!(host.call("other", handle, 1, call), Err(Refused::NoSession));
    assert_eq!(host.end("other", handle), Err(Refused::NoSession));
}

#[test]
fn the_windows_share_a_database_until_its_last_page_ends() {
    let dir = Dir::new("windows");
    let databases = Databases::with_key_files(&dir.0);
    let host = Host::new(databases.clone());
    let (_, _) = opened(&host, "main", "main", "notes");
    let (other, _) = opened(&host, "second", "second", "notes");
    assert_eq!(databases.open_names(), ["notes"]);
    host.end_window("main");
    wait_until(|| databases.open_names() == ["notes"]);
    host.end("second", other).unwrap();
    wait_until(|| databases.open_names().is_empty());
}

#[test]
fn a_reload_ends_the_old_pages_sessions() {
    let dir = Dir::new("reload");
    let databases = Databases::with_key_files(&dir.0);
    let host = Host::new(databases.clone());
    let (handle, _) = opened(&host, "main", "main", "notes");
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(host.ending("main"));
    wait_until(|| databases.open_names().is_empty());
    let call = request(2, "spaces.list", map(&[]));
    assert_eq!(host.call("main", handle, 1, call), Err(Refused::NoSession));
}

#[test]
fn a_call_still_in_flight_when_the_page_reloads_is_answered() {
    let dir = Dir::new("in-flight");
    let databases = Databases::with_key_files(&dir.0);
    let host = Host::new(databases.clone());
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (handle, received) = opened(&host, "main", "main", "notes");
    // The reload begins; the page's last call, sent on pagehide, lands after.
    let ending = host.ending("main");
    host.call("main", handle, 1, request(2, "spaces.create", map(&[])))
        .unwrap();
    assert!(field(&received.answer(2), "ok").is_some());
    // A session the next page opens meanwhile is not the old page's.
    let (next, _) = opened(&host, "main", "main", "notes");
    runtime.block_on(ending);
    let call = request(3, "spaces.list", map(&[]));
    assert_eq!(
        host.call("main", handle, 2, call.clone()),
        Err(Refused::NoSession)
    );
    assert_eq!(host.call("main", next, 1, call), Ok(()));
}

/// How much longer than the hold a close may take: the time a runner busy
/// with the other tests takes to wake the waiting thread once the hold is
/// over, a few timer ticks (15.6 ms each on Windows). Nothing else runs
/// between the hold's end and the close's.
const MARGIN: Duration = Duration::from_millis(500);

#[test]
fn a_close_waits_for_the_pages_writes_and_no_longer_than_the_hold() {
    let dir = Dir::new("closing");
    let host = host(&dir);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (writes, written) = opened(&host, "main", "main", "notes");
    let (_silent, silent) = opened(&host, "side", "side", "notes");

    // The page says it wrote, but the write it sent before has not
    // arrived: the close waits for it, here the whole hold and no longer.
    let closing = host.closing(Some("main"));
    let number = asked(&written, 1);
    host.flushed("main", writes, 2, number).unwrap();
    let waited = timed(&runtime, closing);
    assert!(waited >= HOLD && waited < HOLD + MARGIN, "{waited:?}");
    host.call("main", writes, 1, request(2, "spaces.create", map(&[])))
        .unwrap();
    assert!(field(&written.answer(2), "ok").is_some());

    // A page that writes and says so: once its write is answered, however
    // long that takes the runner, the close goes on without the hold.
    let closing = host.closing(Some("main"));
    let number = asked(&written, 2);
    host.call("main", writes, 3, request(3, "spaces.create", map(&[])))
        .unwrap();
    host.flushed("main", writes, 4, number).unwrap();
    assert!(field(&written.answer(3), "ok").is_some());
    let waited = timed(&runtime, closing);
    assert!(waited < HOLD, "{waited:?}");
    assert!(
        silent
            .all()
            .iter()
            .all(|v| field(v, "event") != Some(&text("closing"))),
        "another window's page was asked"
    );

    // A page that never says so: the quit waits the hold, no longer.
    let waited = timed(&runtime, host.closing(None));
    assert!(waited >= HOLD && waited < HOLD + MARGIN, "{waited:?}");
}

/// The number of the `nth` close `received`'s page was asked to write for.
fn asked(received: &Received, nth: usize) -> u64 {
    let closing = |v: &&Value| field(v, "event") == Some(&text("closing"));
    let all = received.until(|all| all.iter().filter(closing).count() >= nth);
    let ask = all.iter().filter(closing).nth(nth - 1).unwrap();
    let Some(Value::Unsigned(number)) = field(ask, "closing") else {
        panic!("{ask:?}")
    };
    *number
}

/// How long `close` takes, from its start: the hold counts from there.
fn timed(runtime: &tokio::runtime::Runtime, close: impl Future<Output = ()>) -> Duration {
    let start = Instant::now();
    runtime.block_on(close);
    start.elapsed()
}

fn wait_until(ready: impl Fn() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(10), "not in time");
        std::thread::sleep(Duration::from_millis(5));
    }
}
