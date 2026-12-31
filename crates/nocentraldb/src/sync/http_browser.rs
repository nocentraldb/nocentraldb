//! The upload and download URLs of large changes (RFC 0007, "Large
//! changes") in the browser, through `fetch()` (NOC-175). The relay's URLs
//! answer CORS for any origin (NOC-245), so a page of any origin reaches
//! them. As strict as the native client (`http.rs`) where the browser lets
//! it be: a redirect is refused, any status other than success fails, and a
//! download is read as a stream and fails as soon as its body is longer
//! than the size the relay announced, or when it ends shorter. The browser
//! verifies `https://` against its own trust store.

use std::time::Duration;

use js_sys::{Function, Promise, Reflect, Uint8Array};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AbortController, AbortSignal, EventTarget, ReadableStreamDefaultReader, Request, RequestInit,
    RequestRedirect, Response,
};

/// The largest frame the relay accepts: 16 MiB (RFC 0007, "Large
/// changes").
pub(crate) const MAX_FRAME: u64 = 16 * 1024 * 1024;

/// The longest one request for a large change may take, a 16 MiB body
/// included.
const TRANSFER: Duration = Duration::from_secs(5 * 60);

/// The longest a part of a stored file may go without handing a byte to
/// the browser, as native parts have it (NOC-1017). The tests shorten it.
pub(super) const PART_IDLE: Duration = if cfg!(test) {
    Duration::from_millis(200)
} else {
    Duration::from_secs(30)
};

/// The longest a body may go without bytes, as for the native client: a
/// stored file's download takes as long as bytes move.
const IDLE: Duration = Duration::from_secs(30);

/// Why a request failed. A failure never carries the URL, which holds a
/// token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failed {
    /// Not an `http://` or `https://` URL.
    Unsupported,
    /// The request failed, was redirected, took longer than [`TRANSFER`],
    /// a stored file's download went [`IDLE`] without bytes, or its body
    /// ended short of the file's size.
    Network,
    /// The server answered with this status, not success.
    Status(u16),
    /// The body is not of the size it must be, or larger than 16 MiB.
    Size,
}

/// `GET url`: a body of exactly `size` bytes.
pub(crate) async fn get(url: &str, size: u64) -> Result<Vec<u8>, Failed> {
    if size > MAX_FRAME {
        return Err(Failed::Size);
    }
    timed(async {
        let response = fetch("GET", url, None, &[], None).await?;
        if response.status() != 200 {
            return Err(Failed::Status(response.status()));
        }
        let declared = response.headers().get("content-length").ok().flatten();
        if let Some(declared) = declared
            && declared.trim().parse::<u64>().ok() != Some(size)
        {
            return Err(Failed::Size);
        }
        let mut body = Vec::with_capacity(size as usize);
        each_chunk(&response, size, Failed::Size, None, |chunk| {
            body.extend_from_slice(chunk);
            true
        })
        .await?;
        Ok(body)
    })
    .await
}

/// `PUT url` with `body`.
pub(crate) async fn put(url: &str, body: &[u8]) -> Result<(), Failed> {
    put_with(url, body, None, TRANSFER).await
}

/// `PUT url` with a part of a stored file and its SHA-256 in base64 as
/// `x-amz-checksum-sha256`, which the part's presigned URL signs (RFC
/// 0007, "How stored files go to S3"). A browser's `fetch` tells nothing
/// of an upload's progress, so a part has `time`, which the session gives
/// it from what its URL has left (NOC-1017); after one that times out, the
/// session puts one part at a time.
pub(crate) async fn put_part(
    url: &str,
    part: &[u8],
    checksum: &str,
    time: Duration,
) -> Result<(), Failed> {
    put_with(url, part, Some(checksum), time).await
}

/// A `PUT` that may take `time`. Its request is aborted when the time runs
/// out, when the browser goes offline, and when the put is dropped, so
/// that no upload the session gave up keeps sending (NOC-1017). Offline
/// only ends this request: the session's usual retry goes on, and nothing
/// waits for the browser to come back online.
async fn put_with(
    url: &str,
    body: &[u8],
    checksum: Option<&str>,
    time: Duration,
) -> Result<(), Failed> {
    let abort = Abort::new()?;
    let offline = Offline::new();
    let request = async {
        let body = Uint8Array::from(body);
        let headers: &[(&str, &str)] = match checksum {
            Some(checksum) => &[("x-amz-checksum-sha256", checksum)],
            None => &[],
        };
        let response = fetch("PUT", url, Some(&body), headers, Some(&abort.signal())).await?;
        match response.status() {
            200..=299 => Ok(()),
            status => Err(Failed::Status(status)),
        }
    };
    tokio::select! {
        biased;
        went = super::time::timeout(time, request) => went.unwrap_or(Err(Failed::Network)),
        () = offline.wait() => Err(Failed::Network),
    }
}

/// A request's `AbortController`, aborted when this is dropped, which is
/// harmless once the request has answered.
struct Abort(AbortController);

impl Abort {
    fn new() -> Result<Abort, Failed> {
        AbortController::new()
            .map(Abort)
            .map_err(|_| Failed::Unsupported)
    }

    fn signal(&self) -> AbortSignal {
        self.0.signal()
    }
}

impl Drop for Abort {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The global's `offline` event, listened for while this lives; a global
/// that fires none, as Node's, never answers.
struct Offline(Option<(EventTarget, Function, Promise)>);

impl Offline {
    fn new() -> Offline {
        let mut resolve = None;
        let promise = Promise::new(&mut |answer, _| resolve = Some(answer));
        let target: EventTarget = js_sys::global().unchecked_into();
        Offline(resolve.and_then(|resolve| {
            target
                .add_event_listener_with_callback("offline", &resolve)
                .ok()
                .map(|()| (target, resolve, promise))
        }))
    }

    async fn wait(&self) {
        match &self.0 {
            Some((_, _, promise)) => {
                let _ = JsFuture::from(promise.clone()).await;
            }
            None => std::future::pending().await,
        }
    }
}

impl Drop for Offline {
    fn drop(&mut self) {
        if let Some((target, listener, _)) = &self.0 {
            let _ = target.remove_event_listener_with_callback("offline", listener);
        }
    }
}

/// `GET url` of a stored file of `total` sealed bytes, from byte `from` on,
/// with a `Range` header when `from` is not 0: `sink` takes the body piece
/// by piece as it arrives, and stops the download when it answers `false`,
/// so a download that breaks off has kept what came before (RFC 0022, "At
/// the relay"). As natively, it may take as long as bytes move.
pub(crate) async fn get_from(
    url: &str,
    from: u64,
    total: u64,
    sink: &mut impl FnMut(&[u8]) -> bool,
) -> Result<(), Failed> {
    let want = total.checked_sub(from).ok_or(Failed::Size)?;
    let range = format!("bytes={from}-");
    let headers: &[(&str, &str)] = match from {
        0 => &[],
        _ => &[("Range", &range)],
    };
    let response = step(Some(IDLE), fetch("GET", url, None, headers, None)).await?;
    match (response.status(), from) {
        (200, 0) | (206, _) => {}
        (status, _) => return Err(Failed::Status(status)),
    }
    each_chunk(&response, want, Failed::Network, Some(IDLE), sink).await
}

/// `request`, failing with [`Failed::Network`] after `idle`; without one,
/// as long as it takes.
async fn step<T>(
    idle: Option<Duration>,
    request: impl std::future::Future<Output = Result<T, Failed>>,
) -> Result<T, Failed> {
    match idle {
        Some(idle) => super::time::timeout(idle, request)
            .await
            .unwrap_or(Err(Failed::Network)),
        None => request.await,
    }
}

async fn timed<T>(
    request: impl std::future::Future<Output = Result<T, Failed>>,
) -> Result<T, Failed> {
    super::time::timeout(TRANSFER, request)
        .await
        .unwrap_or(Err(Failed::Network))
}

/// `fetch(url)` with `method` and `body`, a redirect refused, through the
/// global's `fetch`, which a window and a worker both have; aborted
/// through `signal` when one is given.
async fn fetch(
    method: &str,
    url: &str,
    body: Option<&Uint8Array>,
    headers: &[(&str, &str)],
    signal: Option<&AbortSignal>,
) -> Result<Response, Failed> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(Failed::Unsupported);
    }
    let init = RequestInit::new();
    init.set_method(method);
    init.set_redirect(RequestRedirect::Error);
    if let Some(signal) = signal {
        init.set_signal(Some(signal));
    }
    if let Some(body) = body {
        init.set_body(body);
    }
    if !headers.is_empty() {
        let set = web_sys::Headers::new().map_err(|_| Failed::Unsupported)?;
        for (name, value) in headers {
            set.set(name, value).map_err(|_| Failed::Unsupported)?;
        }
        init.set_headers(&set);
    }
    let request = Request::new_with_str_and_init(url, &init).map_err(|_| Failed::Unsupported)?;
    let global = js_sys::global();
    let fetch = Reflect::get(&global, &JsValue::from_str("fetch"))
        .ok()
        .and_then(|fetch| fetch.dyn_into::<Function>().ok())
        .ok_or(Failed::Network)?;
    let promise = fetch
        .call1(&global, &request)
        .ok()
        .and_then(|promise| promise.dyn_into::<Promise>().ok())
        .ok_or(Failed::Network)?;
    JsFuture::from(promise)
        .await
        .ok()
        .and_then(|response| response.dyn_into::<Response>().ok())
        .ok_or(Failed::Network)
}

/// The body of `response`, read chunk by chunk, each chunk given to `take`
/// as it arrives: exactly `size` bytes, [`Failed::Size`] as soon as it is
/// longer, `short` when it ends shorter, and [`Failed::Network`] when
/// `take` answers `false`, the body breaks off or, with `idle`, goes that
/// long without bytes (a large change's frame has none, as natively, and
/// the five minutes of its whole request instead). A body nobody reads to its end is cancelled, so the browser stops
/// downloading it.
async fn each_chunk(
    response: &Response,
    size: u64,
    short: Failed,
    idle: Option<Duration>,
    mut take: impl FnMut(&[u8]) -> bool,
) -> Result<(), Failed> {
    let Some(stream) = response.body() else {
        return if size == 0 { Ok(()) } else { Err(short) };
    };
    let mut body = Body {
        reader: stream
            .get_reader()
            .dyn_into::<ReadableStreamDefaultReader>()
            .map_err(|_| Failed::Network)?,
        ended: false,
    };
    let mut got = 0u64;
    while let Some(chunk) = body.next(idle).await? {
        got += u64::from(chunk.length());
        if got > size {
            return Err(Failed::Size);
        }
        if !take(&chunk.to_vec()) {
            return Err(Failed::Network);
        }
    }
    match got == size {
        true => Ok(()),
        false => Err(short),
    }
}

/// A response's body being read; dropped before its end, as when its
/// reader fails, stops or is itself dropped, it cancels the body.
struct Body {
    reader: ReadableStreamDefaultReader,
    ended: bool,
}

impl Body {
    /// The next chunk, or `None` at the end; it waits at most `idle`.
    async fn next(&mut self, idle: Option<Duration>) -> Result<Option<Uint8Array>, Failed> {
        let chunk = step(idle, async {
            JsFuture::from(self.reader.read())
                .await
                .map_err(|_| Failed::Network)
        })
        .await?;
        let done = Reflect::get(&chunk, &JsValue::from_str("done"))
            .ok()
            .and_then(|done| done.as_bool())
            .ok_or(Failed::Network)?;
        if done {
            self.ended = true;
            return Ok(None);
        }
        Reflect::get(&chunk, &JsValue::from_str("value"))
            .ok()
            .and_then(|value| value.dyn_into::<Uint8Array>().ok())
            .map(Some)
            .ok_or(Failed::Network)
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        if !self.ended {
            // The cancel of a body that already broke off rejects; it is
            // awaited so that no rejection goes unhandled.
            let cancelled = JsFuture::from(self.reader.cancel());
            wasm_bindgen_futures::spawn_local(async move {
                let _ = cancelled.await;
            });
        }
    }
}

#[cfg(test)]
#[path = "http_browser_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "http_browser_put_tests.rs"]
mod put_tests;
