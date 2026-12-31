//! A part of a stored file on its way up in a browser (NOC-1017). It goes
//! up through `XMLHttpRequest`, whose upload events let it go on as long
//! as it makes progress: it fails after [`PART_IDLE`](super::PART_IDLE)
//! without progress, between two events or from its last one to the
//! answer, however long the whole part takes, and whatever time the
//! session gives it. Its request is aborted when it fails, when the
//! browser goes offline and when the put is dropped, so that no upload
//! the session gave up keeps the line busy. Against a fake
//! `XMLHttpRequest` that each test scripts and an `offline` event the test
//! fires, so these run in Node, in the gates.

use std::time::Duration;

use wasm_bindgen::JsValue;
use wasm_bindgen_test::wasm_bindgen_test as test;

use super::super::time::{Instant, sleep};
use super::{Failed, PART_IDLE as IDLE, put_part};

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

/// Puts a fake `XMLHttpRequest` in place whose `send` runs `script` with
/// the request as `x`. The script hands bytes over with
/// `x.upload.onprogress?.({ loaded, total })`, ends the upload with
/// `x.upload.onload?.()`, and answers with `x.status = n; x.onload?.()`.
/// The request's `responseURL` is the URL it opened, unless the script
/// sets another, as a redirect does.
fn xhr(script: &str) {
    run(&format!(
        r#"
        globalThis.lastXhr = undefined;
        globalThis.XMLHttpRequest = class {{
            constructor() {{
                this.upload = {{}};
                this.status = 0;
                this.aborted = false;
                this.headers = {{}};
                globalThis.lastXhr = this;
            }}
            open(method, url) {{ this.method = method; this.url = url; this.responseURL = url; }}
            setRequestHeader(name, value) {{ this.headers[name] = value; }}
            send(body) {{
                this.size = body?.byteLength;
                const x = this;
                const later = (ms, f) => setTimeout(() => {{ if (!x.aborted) f(); }}, ms);
                {script}
            }}
            abort() {{ this.aborted = true; }}
        }};
        // Node's global is no event target, as a worker's is.
        if (typeof globalThis.addEventListener !== "function") {{
            const target = new EventTarget();
            globalThis.addEventListener = target.addEventListener.bind(target);
            globalThis.removeEventListener = target.removeEventListener.bind(target);
            globalThis.dispatchEvent = target.dispatchEvent.bind(target);
        }}
    "#
    ));
}

/// Whether the last request was aborted.
fn aborted() -> bool {
    run("return globalThis.lastXhr?.aborted === true;").is_truthy()
}

/// Fires the global's `offline` event.
fn go_offline() {
    run(r#"globalThis.dispatchEvent(new Event("offline"));"#);
}

const URL: &str = "https://bucket.s3.test/parts/1?X-Amz-Expires=900";

#[test]
async fn a_part_that_keeps_moving_finishes_though_it_takes_longer_than_its_time() {
    // Ten steps of 50 ms each: half a second in all, longer than the idle
    // time and five times its own time.
    xhr(r#"
        for (let i = 1; i <= 10; i += 1) {
            later(50 * i, () => x.upload.onprogress?.({ loaded: i, total: 10 }));
        }
        later(520, () => x.upload.onload?.());
        later(540, () => { x.status = 200; x.onload?.(); });
    "#);
    let went = put_part(URL, &[1; 16], "c2hh", Duration::from_millis(100)).await;
    assert_eq!(went, Ok(()));
    assert_eq!(
        run("return [globalThis.lastXhr.method, globalThis.lastXhr.headers['x-amz-checksum-sha256'], globalThis.lastXhr.size].join(' ');")
            .as_string(),
        Some("PUT c2hh 16".into())
    );
}

#[test]
async fn a_part_whose_bytes_stop_fails_after_the_idle_time_and_is_aborted() {
    xhr(r#"
        later(20, () => x.upload.onprogress?.({ loaded: 1, total: 10 }));
        later(40, () => x.upload.onprogress?.({ loaded: 2, total: 10 }));
    "#);
    let start = Instant::now();
    let went = put_part(URL, &[1; 16], "c2hh", Duration::from_secs(30)).await;
    assert_eq!(went, Err(Failed::Network));
    let took = start.elapsed();
    assert!(took >= IDLE, "not before the idle time: {took:?}");
    assert!(took < IDLE * 4, "not after its whole time: {took:?}");
    assert!(aborted(), "the browser stops sending it");
}

#[test]
async fn after_its_last_byte_a_part_waits_the_idle_time_for_the_answer() {
    // The socket's buffer drains for most of the idle time before the
    // server answers, and the part's own time is far shorter.
    xhr(r#"
        later(10, () => x.upload.onprogress?.({ loaded: 10, total: 10 }));
        later(20, () => x.upload.onload?.());
        later(20 + IDLE_MS * 3 / 4, () => { x.status = 200; x.onload?.(); });
    "#
    .replace("IDLE_MS", &IDLE.as_millis().to_string())
    .as_str());
    let went = put_part(URL, &[1; 16], "c2hh", Duration::from_millis(1)).await;
    assert_eq!(went, Ok(()));
}

#[test]
async fn a_part_whose_answer_does_not_come_within_the_idle_time_fails_and_is_aborted() {
    xhr(r#"
        later(10, () => x.upload.onload?.());
    "#);
    let start = Instant::now();
    let went = put_part(URL, &[1; 16], "c2hh", Duration::from_secs(30)).await;
    assert_eq!(went, Err(Failed::Network));
    let took = start.elapsed();
    assert!(took >= IDLE, "not before the idle time: {took:?}");
    assert!(took < IDLE * 4, "not after its whole time: {took:?}");
    assert!(aborted(), "the browser stops waiting for it");
}

#[test]
async fn a_part_the_server_refuses_fails_with_its_status() {
    xhr(r#"
        later(10, () => x.upload.onload?.());
        later(20, () => { x.status = 403; x.onload?.(); });
    "#);
    let went = put_part(URL, &[1; 16], "c2hh", Duration::from_secs(30)).await;
    assert_eq!(went, Err(Failed::Status(403)));
}

#[test]
async fn a_part_whose_connection_fails_fails_as_a_network_error() {
    xhr(r#"
        later(10, () => x.onerror?.());
    "#);
    let went = put_part(URL, &[1; 16], "c2hh", Duration::from_secs(30)).await;
    assert_eq!(went, Err(Failed::Network));
}

#[test]
async fn a_part_fails_at_once_when_the_browser_goes_offline() {
    xhr("");
    wasm_bindgen_futures::spawn_local(async {
        sleep(Duration::from_millis(20)).await;
        go_offline();
    });
    let start = Instant::now();
    let went = put_part(URL, &[1; 16], "c2hh", Duration::from_secs(30)).await;
    assert_eq!(went, Err(Failed::Network));
    assert!(start.elapsed() < IDLE, "before the idle time");
    assert!(aborted(), "the browser stops sending it");
}

#[test]
async fn a_part_whose_put_is_dropped_has_its_request_aborted() {
    xhr("");
    tokio::select! {
        _ = put_part(URL, &[1; 16], "c2hh", Duration::from_secs(30)) => panic!("it answered"),
        () = sleep(Duration::from_millis(20)) => {}
    }
    assert!(aborted(), "the browser stops sending it");
}

#[test]
async fn a_part_to_a_url_that_is_not_http_is_refused_before_it_is_sent() {
    xhr(r#"
        later(10, () => { x.status = 200; x.onload?.(); });
    "#);
    let went = put_part(
        "ftp://bucket.s3.test/parts/1",
        &[1; 16],
        "c2hh",
        Duration::from_secs(30),
    )
    .await;
    assert_eq!(went, Err(Failed::Unsupported));
    assert!(
        run("return globalThis.lastXhr === undefined;").is_truthy(),
        "no request was made"
    );
}

#[test]
async fn a_part_whose_answer_comes_from_another_url_fails() {
    // A redirect the browser followed: a login page answering 200 is no
    // part that went up.
    xhr(r#"
        later(10, () => x.upload.onload?.());
        later(20, () => {
            x.responseURL = "https://login.example.test/?next=1";
            x.status = 200;
            x.onload?.();
        });
    "#);
    let went = put_part(URL, &[1; 16], "c2hh", Duration::from_secs(30)).await;
    assert_eq!(went, Err(Failed::Network));
}

#[test]
async fn upload_events_that_hand_over_no_more_bytes_are_no_progress() {
    // An engine that repeats its last event on a stalled upload.
    xhr(r#"
        later(10, () => x.upload.onprogress?.({ loaded: 4, total: 10 }));
        for (let i = 1; i <= 40; i += 1) {
            later(10 + 50 * i, () => x.upload.onprogress?.({ loaded: 4, total: 10 }));
        }
    "#);
    let start = Instant::now();
    let went = put_part(URL, &[1; 16], "c2hh", Duration::from_secs(30)).await;
    assert_eq!(went, Err(Failed::Network));
    let took = start.elapsed();
    assert!(took >= IDLE, "not before the limit: {took:?}");
    assert!(
        took < IDLE * 4,
        "the repeated events did not keep it alive: {took:?}"
    );
    assert!(aborted(), "the browser stops sending it");
}
