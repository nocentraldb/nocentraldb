//! A stored file's download in a browser (RFC 0022, "At the relay"; pm,
//! 2026-12-29, NOC-853): the body goes to the sink piece by piece as it
//! arrives, so a download that breaks off keeps what came, and a body
//! that is too long, or one nobody reads any longer, is cancelled. Against
//! a `fetch` the test puts in place of the global's, so these run in Node,
//! in the gates.

use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen_test::wasm_bindgen_test as test;

use super::{Failed, get_from};

#[wasm_bindgen(inline_js = r#"
export function serve(chunks, breaks) {
    globalThis.bodyCancelled = false;
    globalThis.fetch = async () =>
        new Response(
            new ReadableStream({
                // One chunk on each pull, so the stream is still open when
                // the reader stops reading.
                pull(controller) {
                    const next = chunks.shift();
                    if (next !== undefined) controller.enqueue(next);
                    else if (breaks) controller.error(new Error("the body broke off"));
                    else controller.close();
                },
                cancel() {
                    globalThis.bodyCancelled = true;
                },
            }),
            { status: 200 },
        );
}
export function cancelled() {
    return globalThis.bodyCancelled === true;
}
"#)]
extern "C" {
    /// Makes the global's `fetch` answer 200 with `chunks` as its body,
    /// which then ends, or breaks off when `breaks`.
    fn serve(chunks: Vec<js_sys::Uint8Array>, breaks: bool);
    /// Whether the last body was cancelled.
    fn cancelled() -> bool;
}

fn chunk(len: usize, fill: u8) -> js_sys::Uint8Array {
    js_sys::Uint8Array::from(&vec![fill; len][..])
}

const URL: &str = "http://relay.test/files/0011";

#[test]
async fn a_body_that_breaks_off_has_given_the_sink_what_came_before() {
    serve(vec![chunk(1000, 1), chunk(500, 2)], true);
    let mut got = Vec::new();
    let result = get_from(URL, 0, 4000, &mut |bytes| {
        got.extend_from_slice(bytes);
        true
    })
    .await;
    assert_eq!(result, Err(Failed::Network));
    assert_eq!(got.len(), 1500, "the sink holds what arrived");
    assert!(got[..1000].iter().all(|b| *b == 1));
}

#[test]
async fn a_body_longer_than_the_file_fails_and_is_cancelled() {
    serve(vec![chunk(3000, 1), chunk(2000, 2), chunk(10, 3)], false);
    let mut got = 0;
    let result = get_from(URL, 0, 4000, &mut |bytes| {
        got += bytes.len();
        true
    })
    .await;
    assert_eq!(result, Err(Failed::Size));
    assert!(got <= 4000, "never more than the file");
    assert!(cancelled(), "the browser stops downloading the rest");
}

#[test]
async fn a_body_the_sink_refuses_is_cancelled() {
    serve(vec![chunk(1000, 1), chunk(1000, 2), chunk(1000, 3)], false);
    let mut calls = 0;
    let result = get_from(URL, 0, 3000, &mut |_| {
        calls += 1;
        false
    })
    .await;
    assert_eq!(result, Err(Failed::Network));
    assert_eq!(calls, 1, "nothing after the sink said no");
    assert!(cancelled(), "the browser stops downloading the rest");
}

#[test]
async fn a_body_that_ends_short_fails() {
    serve(vec![chunk(1000, 1)], false);
    let mut got = 0;
    let result = get_from(URL, 0, 4000, &mut |bytes| {
        got += bytes.len();
        true
    })
    .await;
    assert_eq!(result, Err(Failed::Network));
    assert_eq!(got, 1000);
}
