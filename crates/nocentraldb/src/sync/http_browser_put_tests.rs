//! A part of a stored file on its way up in a browser (NOC-1017): it has
//! the time the session gives it, and its request is aborted when that
//! time runs out, when the browser goes offline, and when the put is
//! dropped, so that no upload the session gave up keeps the line busy.
//! Against a `fetch` that never answers and an `offline` event the test
//! fires, so these run in Node, in the gates.

use std::time::Duration;

use wasm_bindgen::JsValue;
use wasm_bindgen_test::wasm_bindgen_test as test;

use super::super::time::{Instant, sleep};
use super::{Failed, put_part};

/// Runs `body` as a JavaScript function of no arguments and answers what
/// it returns. The helpers are built this way, not with `inline_js`: an
/// `inline_js` module of its own here made the loading of the test binary
/// in a dedicated worker hang now and then (NOC-1017).
fn run(body: &str) -> JsValue {
    use wasm_bindgen::JsCast;
    let global = js_sys::global();
    let constructor: js_sys::Function = js_sys::Reflect::get(&global, &"Function".into())
        .expect("the global's Function")
        .unchecked_into();
    let helper: js_sys::Function =
        js_sys::Reflect::construct(&constructor, &js_sys::Array::of1(&body.into()))
            .expect("the helper compiles")
            .unchecked_into();
    helper.call0(&JsValue::NULL).expect("the helper runs")
}

/// Makes the global's `fetch` never answer, and keeps the signal of its
/// last request.
fn hang() {
    run(r#"
        globalThis.lastSignal = undefined;
        globalThis.fetch = (request) => {
            globalThis.lastSignal = request.signal;
            return new Promise(() => {});
        };
        // Node's global is no event target, as a worker's is.
        if (typeof globalThis.addEventListener !== "function") {
            const target = new EventTarget();
            globalThis.addEventListener = target.addEventListener.bind(target);
            globalThis.removeEventListener = target.removeEventListener.bind(target);
            globalThis.dispatchEvent = target.dispatchEvent.bind(target);
        }
    "#);
}

/// Whether the last request's signal was aborted.
fn aborted() -> bool {
    run("return globalThis.lastSignal?.aborted === true;").is_truthy()
}

/// Fires the global's `offline` event.
fn go_offline() {
    run(r#"globalThis.dispatchEvent(new Event("offline"));"#);
}

const URL: &str = "https://bucket.s3.test/parts/1?X-Amz-Expires=900";

#[test]
async fn a_part_whose_time_runs_out_fails_and_its_request_is_aborted() {
    hang();
    let went = put_part(URL, &[1; 16], "c2hh", Duration::from_millis(50)).await;
    assert_eq!(went, Err(Failed::Network));
    assert!(aborted(), "the browser stops sending it");
}

#[test]
async fn a_part_fails_at_once_when_the_browser_goes_offline() {
    hang();
    wasm_bindgen_futures::spawn_local(async {
        sleep(Duration::from_millis(20)).await;
        go_offline();
    });
    let start = Instant::now();
    let went = put_part(URL, &[1; 16], "c2hh", Duration::from_secs(30)).await;
    assert_eq!(went, Err(Failed::Network));
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "not after its time"
    );
    assert!(aborted(), "the browser stops sending it");
}

#[test]
async fn a_part_whose_put_is_dropped_has_its_request_aborted() {
    hang();
    tokio::select! {
        _ = put_part(URL, &[1; 16], "c2hh", Duration::from_secs(30)) => panic!("it answered"),
        () = sleep(Duration::from_millis(20)) => {}
    }
    assert!(aborted(), "the browser stops sending it");
}
