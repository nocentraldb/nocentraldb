//! A part of a stored file on its way up in a browser, through
//! `XMLHttpRequest` (NOC-1017). `fetch` reports no upload progress, so a
//! part through it could only have a total time; the request's upload
//! events let it go on as long as it makes progress. A part fails after
//! [`PART_IDLE`] without progress, between two events that hand more
//! bytes over or from its last one to the answer, however long the whole
//! part takes. Its request is aborted when it fails, when the browser goes
//! offline and when the put is dropped, so that no upload the session gave
//! up keeps the line busy.
//!
//! As `fetch` here and the native client, a part refuses a URL that is not
//! `http://` or `https://`, and an answer from anywhere but its URL fails
//! it. Unlike them, `XMLHttpRequest` follows a redirect and cannot be told
//! not to, so the browser may already have sent the part's bytes to the
//! new place. They are sealed, and only the storage server that gets them
//! anyway can send the redirect.

use std::time::Duration;

use js_sys::{Reflect, Uint8Array};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Url, XmlHttpRequest};

use super::super::time::{Instant, timeout};
use super::{Failed, Offline, PART_IDLE, http_only};

/// What a part's request tells its put.
enum Heard {
    /// The browser has taken this many bytes of the body.
    Progress(f64),
    /// The browser took the whole body.
    Sent,
    /// The server answered with this status, from this URL.
    Answered(u16, String),
    /// The request failed or was aborted.
    Failed,
}

/// `PUT url` with a part of a stored file and its SHA-256 in base64 as
/// `x-amz-checksum-sha256`, which the part's presigned URL signs (RFC
/// 0007, "How stored files go to S3"). `time` is for a client with one
/// time for the whole request; a part here has [`PART_IDLE`] for each
/// step instead, and it is not read.
pub(crate) async fn put_part(
    url: &str,
    part: &[u8],
    checksum: &str,
    time: Duration,
) -> Result<(), Failed> {
    let _ = time;
    http_only(url)?;
    let offline = Offline::new();
    let (tx, mut rx) = unbounded_channel();
    let request = Request::send(url, part, checksum, tx)?;
    let heard = async {
        let mut deadline = Instant::now() + PART_IDLE;
        let mut handed = 0.0;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match timeout(left, rx.recv()).await {
                // Only an event that hands more bytes over is progress: an
                // engine may repeat its last one on a stalled upload.
                Ok(Some(Heard::Progress(loaded))) if loaded > handed => {
                    handed = loaded;
                    deadline = Instant::now() + PART_IDLE;
                }
                Ok(Some(Heard::Progress(_))) => {}
                Ok(Some(Heard::Sent)) => deadline = Instant::now() + PART_IDLE,
                Ok(Some(Heard::Answered(_, from))) if !same_url(url, &from) => {
                    return Err(Failed::Network);
                }
                Ok(Some(Heard::Answered(status, _))) => {
                    return match status {
                        200..=299 => Ok(()),
                        status => Err(Failed::Status(status)),
                    };
                }
                Ok(Some(Heard::Failed) | None) | Err(_) => return Err(Failed::Network),
            }
        }
    };
    let went = tokio::select! {
        biased;
        went = heard => went,
        () = offline.wait() => Err(Failed::Network),
    };
    request.finish(went.is_ok() || matches!(went, Err(Failed::Status(_))));
    went
}

/// A part's request with its handlers. Dropped, it is aborted unless it
/// answered, and its handlers are taken off before they go.
struct Request {
    xhr: XmlHttpRequest,
    answered: bool,
    _handlers: [Closure<dyn FnMut(JsValue)>; 4],
}

impl Request {
    /// Opens and sends the request; each event goes to `tx`.
    fn send(
        url: &str,
        part: &[u8],
        checksum: &str,
        tx: UnboundedSender<Heard>,
    ) -> Result<Request, Failed> {
        let xhr = XmlHttpRequest::new().map_err(|_| Failed::Network)?;
        let upload = xhr.upload().map_err(|_| Failed::Network)?;
        let on = |heard: fn(&XmlHttpRequest, &JsValue) -> Heard| {
            let tx = tx.clone();
            let xhr = xhr.clone();
            Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
                let _ = tx.send(heard(&xhr, &event));
            })
        };
        let progress = on(|_, event| {
            let loaded = Reflect::get(event, &"loaded".into()).ok();
            Heard::Progress(loaded.and_then(|loaded| loaded.as_f64()).unwrap_or(0.0))
        });
        let sent = on(|_, _| Heard::Sent);
        let answered = on(|xhr, _| Heard::Answered(xhr.status().unwrap_or(0), xhr.response_url()));
        let failed = on(|_, _| Heard::Failed);
        // Upload handlers set before `send`, or the browser fires none.
        upload.set_onprogress(Some(progress.as_ref().unchecked_ref()));
        upload.set_onload(Some(sent.as_ref().unchecked_ref()));
        xhr.set_onload(Some(answered.as_ref().unchecked_ref()));
        xhr.set_onerror(Some(failed.as_ref().unchecked_ref()));
        xhr.set_onabort(Some(failed.as_ref().unchecked_ref()));
        xhr.set_ontimeout(Some(failed.as_ref().unchecked_ref()));
        let request = Request {
            xhr,
            answered: false,
            _handlers: [progress, sent, answered, failed],
        };
        request
            .xhr
            .open("PUT", url)
            .map_err(|_| Failed::Unsupported)?;
        request
            .xhr
            .set_request_header("x-amz-checksum-sha256", checksum)
            .map_err(|_| Failed::Network)?;
        request
            .xhr
            .send_with_opt_buffer_source(Some(&Uint8Array::from(part)))
            .map_err(|_| Failed::Network)?;
        Ok(request)
    }

    /// Notes whether the server answered, so that the drop does not abort
    /// a request that ended.
    fn finish(mut self, answered: bool) {
        self.answered = answered;
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        if let Ok(upload) = self.xhr.upload() {
            upload.set_onprogress(None);
            upload.set_onload(None);
        }
        self.xhr.set_onload(None);
        self.xhr.set_onerror(None);
        self.xhr.set_onabort(None);
        self.xhr.set_ontimeout(None);
        if !self.answered {
            let _ = self.xhr.abort();
        }
    }
}

/// Whether `answered`, the URL an answer came from, is the part's `url`:
/// both parsed and serialised alike, their fragments removed. A URL that
/// does not parse is another one.
fn same_url(url: &str, answered: &str) -> bool {
    let plain = |url: &str| {
        Url::new(url).ok().map(|url| {
            url.set_hash("");
            url.href()
        })
    };
    matches!((plain(url), plain(answered)), (Some(a), Some(b)) if a == b)
}
