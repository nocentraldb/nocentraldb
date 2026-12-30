//! A part of a stored file on its way up in a browser (NOC-1017): it has
//! the time the session gives it, and its request is aborted when that
//! time runs out, when the browser goes offline, and when the put is
//! dropped, so that no upload the session gave up keeps the line busy.
//! Against a `fetch` that never answers and an `offline` event the test
//! fires, so these run in Node, in the gates.

use std::time::Duration;

use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen_test::wasm_bindgen_test as test;

use super::super::time::{Instant, sleep};
use super::{Failed, put_part};

#[wasm_bindgen(inline_js = r#"
export function hang() {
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
}
export function aborted() {
    return globalThis.lastSignal?.aborted === true;
}
export function goOffline() {
    globalThis.dispatchEvent(new Event("offline"));
}
"#)]
extern "C" {
    /// Makes the global's `fetch` never answer, and keeps the signal of
    /// its last request.
    fn hang();
    /// Whether the last request's signal was aborted.
    fn aborted() -> bool;
    /// Fires the global's `offline` event.
    #[wasm_bindgen(js_name = goOffline)]
    fn go_offline();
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
