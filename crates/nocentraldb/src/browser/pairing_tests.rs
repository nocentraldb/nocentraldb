//! Pairing a database on OPFS in a dedicated worker with one scan, the
//! answer through the relay (NOC-993; RFC 0019, "One scan, the answer
//! through the mailbox"): the worker's database waits for an answer from
//! the account of a native Rust device, that device pairs it with the
//! worker's invitation through the relay, and both then sync a space of the
//! account.
//!
//! The native device is the example `browser_peer`, which the `sdk-keys`
//! step of browser-view.yml starts on the harness's relay and drives, one
//! command per request, through a small HTTP server at the URL this module
//! is built with, `NCDB_TEST_PEER`, by default `http://127.0.0.1:7712`.
//! Node runs none of this: it is ignored there.

use js_sys::{Function, Promise, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::wasm_bindgen_test as test;
use web_sys::{Request, RequestInit, Response};

use super::fresh;
use super::sync::RELAY;
use crate::members::NoticeCode;
use crate::sync::time::{Instant, sleep};
use crate::sync::{Connection, SyncStatus};
use crate::value::Value;
use crate::{Db, ObjectId, OpenOptions, SpaceId};

const LOCK: &str = include_str!("../../tests/model/model.lock.json");

/// The harness's HTTP server in front of the native device.
const PEER: &str = match option_env!("NCDB_TEST_PEER") {
    Some(url) => url,
    None => "http://127.0.0.1:7712",
};

/// How long a test waits for syncing.
const WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Sends the native device one command and gives its answer, the text
/// after `ok`; panics on its `err`.
async fn peer(command: &str) -> String {
    let init = RequestInit::new();
    init.set_method("POST");
    init.set_body(&JsValue::from_str(command));
    let request = Request::new_with_str_and_init(PEER, &init).expect("a request");
    let global = js_sys::global();
    let fetch: Function = Reflect::get(&global, &JsValue::from_str("fetch"))
        .unwrap()
        .dyn_into()
        .unwrap();
    let promise: Promise = fetch.call1(&global, &request).unwrap().dyn_into().unwrap();
    let response: Response = JsFuture::from(promise)
        .await
        .unwrap_or_else(|e| panic!("the native device is not reached: {e:?}"))
        .dyn_into()
        .unwrap();
    let text = JsFuture::from(response.text().unwrap())
        .await
        .unwrap()
        .as_string()
        .unwrap();
    assert!(response.ok(), "the native device: {command}: {text}");
    text
}

/// Polls `future`, which must not wait.
fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("an SDK call waited"),
    }
}

/// Waits until `done` holds.
async fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < WAIT, "{what}: not in time");
        sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// Waits until `db` is connected and the relay confirmed every change of
/// its member.
async fn synced(db: &Db) -> SyncStatus {
    let mut status = db.sync().current();
    eventually("synced", || {
        status = db.sync().current();
        status.connection == Connection::Connected && status.unconfirmed == 0
    })
    .await;
    status
}

/// The title of `task` as `db` holds it, once it holds the task.
fn title(db: &Db, space: SpaceId, task: ObjectId) -> Option<String> {
    let space = now(db.spaces().get(space)).ok()?;
    let task = now(space.get("tasks", task)).ok()??;
    task.get::<&str>("title").ok()?.map(str::to_owned)
}

#[test]
#[ignore = "needs the harness's relay and native device: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_database_waits_for_pairing_and_a_native_device_pairs_it_through_the_relay() {
    // The native device's account holds a space, so the relay serves its
    // mailbox.
    let created = peer("create").await;
    let (space, task) = created.split_once(' ').expect("a space and a task");
    let space: SpaceId = space.parse().unwrap();
    let task: ObjectId = task.parse().unwrap();
    let identity = peer("identity").await;

    let name = fresh("pairing");
    let options = OpenOptions::new(LOCK).browser(&name).relay(RELAY).pairing();
    let db = Db::open(options).await.expect("a waiting database opens");
    let wait = db
        .account()
        .wait_for_pairing(&identity)
        .await
        .expect("the relay takes the wait");
    let invitation = now(db.invitation());

    let added = peer(&format!("pair {invitation}")).await;
    assert_eq!(added, space.to_string());
    let notices = wait.completed().await.expect("the pairing completes");
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
    assert_eq!(db.account().identity(), Some(identity));

    // A write of the native device reaches the worker, and one of the
    // worker reaches the native device.
    eventually("the worker holds the native device's task", || {
        title(&db, space, task).as_deref() == Some("from Rust")
    })
    .await;
    let project = now(db.spaces().get(space)).unwrap();
    let written = now(project.write(|tx| {
        tx.create("tasks", [("title", Value::from("from the worker"))])?;
        Ok(())
    }))
    .unwrap()
    .ids[0];
    let status = synced(&db).await;
    assert_eq!(status.refused, 0, "the relay refused the worker's change");
    peer(&format!("holds {space} {written}")).await;
}
