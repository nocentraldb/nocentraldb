//! A part of a stored file on its way up in a browser, through
//! `XMLHttpRequest` (NOC-1017). `fetch` reports no upload progress, so a
//! part through it could only have a total time; the request's upload
//! events give it an idle timeout as native parts have. While its bytes
//! are handed to the browser, a part fails after [`PART_IDLE`] without
//! one. After the last byte it waits for the answer as long as the
//! session gives it: the browser counts a byte once the socket took it,
//! and on a slow line the socket's buffer, megabytes on some systems,
//! still drains for longer than the idle time. Its request is aborted when
//! it fails, when the browser goes offline and when the put is dropped,
//! so that no upload the session gave up keeps the line busy.

use std::time::Duration;

use js_sys::Uint8Array;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::XmlHttpRequest;

use super::super::time::{Instant, timeout};
use super::{Failed, Offline, PART_IDLE};

/// What a part's request tells its put.
enum Heard {
    /// The browser took more of the body.
    Progress,
    /// The browser took the whole body.
    Sent,
    /// The server answered with this status.
    Answered(u16),
    /// The request failed or was aborted.
    Failed,
}

/// `PUT url` with a part of a stored file and its SHA-256 in base64 as
/// `x-amz-checksum-sha256`, which the part's presigned URL signs (RFC
/// 0007, "How stored files go to S3"). `time` is how long the part waits
/// for the answer after its last byte; the session gives it from what its
/// URL has left (NOC-1017).
pub(crate) async fn put_part(
    url: &str,
    part: &[u8],
    checksum: &str,
    time: Duration,
) -> Result<(), Failed> {
    let offline = Offline::new();
    let (tx, mut rx) = unbounded_channel();
    let request = Request::send(url, part, checksum, tx)?;
    let heard = async {
        let mut answer_by = None;
        loop {
            let wait = match answer_by {
                None => PART_IDLE,
                Some(by) => Instant::saturating_duration_since(&by, Instant::now()),
            };
            match timeout(wait, rx.recv()).await {
                Ok(Some(Heard::Progress)) => {}
                Ok(Some(Heard::Sent)) => {
                    answer_by.get_or_insert(Instant::now() + time);
                }
                Ok(Some(Heard::Answered(status))) => {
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
    _handlers: [Closure<dyn FnMut()>; 4],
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
        let on = |heard: fn(&XmlHttpRequest) -> Heard| {
            let tx = tx.clone();
            let xhr = xhr.clone();
            Closure::<dyn FnMut()>::new(move || {
                let _ = tx.send(heard(&xhr));
            })
        };
        let progress = on(|_| Heard::Progress);
        let sent = on(|_| Heard::Sent);
        let answered = on(|xhr| Heard::Answered(xhr.status().unwrap_or(0)));
        let failed = on(|_| Heard::Failed);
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
