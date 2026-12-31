//! The sessions of the app's pages, apart from Tauri (RFC 0020, "A session
//! per page"): each runs on a task of its own, answers its calls one at a
//! time in the order the page sent them, and sends the answers and the
//! events through one sink in the order the core gives them. A session
//! ends when its page closes it, reloads or navigates, or its window is
//! destroyed; the calls it already sent are answered first.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::time::Duration;

use nocentraldb::bridge::cbor::{self, Key, Value};
use nocentraldb::bridge::{Bridge, Databases, Events};
use tokio::sync::{Notify, mpsc};

use crate::texts;

/// Where a session's answers and events go: the page's channel.
pub(crate) type Sink = Arc<dyn Fn(Vec<u8>) + Send + Sync>;

/// How long a window's close or a quit waits for its pages at most (RFC
/// 0020, "Rich text"; NOC-669, Q6).
pub(crate) const HOLD: Duration = Duration::from_secs(1);

/// The sessions of every page of the app, on the databases of one
/// directory.
pub(crate) struct Host {
    databases: Databases,
    sessions: Arc<Mutex<BTreeMap<u64, Entry>>>,
    next: AtomicU64,
    next_closing: AtomicU64,
}

/// One session as the host reaches it.
struct Entry {
    webview: String,
    window: String,
    input: mpsc::UnboundedSender<Input>,
    flushed: Arc<Flushed>,
}

/// What a page sends a session after `open`, numbered in the order it
/// sent it.
enum Input {
    Call(u64, Vec<u8>),
    /// The page's hooks wrote what they held for the close `closing`.
    Flushed(u64, u64),
    /// The window closes or the app quits: the page is asked to write what
    /// its hooks hold, at once, beside its numbered calls.
    Closing(u64),
}

/// The newest close a session's page has written for.
#[derive(Default)]
struct Flushed {
    closings: Mutex<BTreeSet<u64>>,
    notify: Notify,
}

/// Why the host refused a request of a page.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// No session of this page has that handle.
    NoSession,
}

impl Host {
    pub(crate) fn new(databases: Databases) -> Host {
        Host {
            databases,
            sessions: Arc::new(Mutex::new(BTreeMap::new())),
            next: AtomicU64::new(0),
            next_closing: AtomicU64::new(0),
        }
    }

    fn sessions(&self) -> MutexGuard<'_, BTreeMap<u64, Entry>> {
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Starts a session of the page in `webview`, a webview of `window`,
    /// with the bridge's `open` request: answers its handle at once, and the
    /// answer to `open` comes through `sink`, as every later one does.
    pub(crate) fn open(&self, webview: &str, window: &str, request: Vec<u8>, sink: Sink) -> u64 {
        let handle = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (input, inputs) = mpsc::unbounded_channel();
        let flushed = Arc::new(Flushed::default());
        self.sessions().insert(
            handle,
            Entry {
                webview: webview.to_owned(),
                window: window.to_owned(),
                input,
                flushed: flushed.clone(),
            },
        );
        let session = self.databases.session();
        tauri::async_runtime::spawn(run(session, request, inputs, sink, flushed));
        handle
    }

    /// Answers the bridge's `deleteDatabase` request, outside any session
    /// (NOC-531): a database a session of any window has open is refused.
    pub(crate) async fn delete_database(&self, request: Vec<u8>) -> Vec<u8> {
        self.databases.session().handle(&request).await
    }

    /// The call numbered `seq` of the session `handle` of the page in
    /// `webview`.
    pub(crate) fn call(
        &self,
        webview: &str,
        handle: u64,
        seq: u64,
        request: Vec<u8>,
    ) -> Result<(), Refused> {
        self.send(webview, handle, Input::Call(seq, request))
    }

    /// The page wrote what its hooks held for the close `closing`, after
    /// its call `seq`.
    pub(crate) fn flushed(
        &self,
        webview: &str,
        handle: u64,
        seq: u64,
        closing: u64,
    ) -> Result<(), Refused> {
        self.send(webview, handle, Input::Flushed(seq, closing))
    }

    fn send(&self, webview: &str, handle: u64, input: Input) -> Result<(), Refused> {
        let sessions = self.sessions();
        match sessions.get(&handle) {
            Some(entry) if entry.webview == webview => {
                let _ = entry.input.send(input);
                Ok(())
            }
            _ => Err(Refused::NoSession),
        }
    }

    /// Ends the session `handle` of the page in `webview`.
    pub(crate) fn end(&self, webview: &str, handle: u64) -> Result<(), Refused> {
        let mut sessions = self.sessions();
        match sessions.get(&handle) {
            Some(entry) if entry.webview == webview => {
                sessions.remove(&handle);
                Ok(())
            }
            _ => Err(Refused::NoSession),
        }
    }

    /// The page in `webview` reloads or navigates: its sessions end after
    /// [`HOLD`], so that a call it sent on its way out, such as from
    /// `pagehide`, that reaches the plugin after the next page began to
    /// load is still answered. A session the next page opens meanwhile is
    /// not ended.
    pub(crate) fn ending(&self, webview: &str) -> impl Future<Output = ()> + use<> {
        let old: Vec<u64> = self
            .sessions()
            .iter()
            .filter(|(_, entry)| entry.webview == webview)
            .map(|(handle, _)| *handle)
            .collect();
        let sessions = self.sessions.clone();
        async move {
            tokio::time::sleep(HOLD).await;
            sessions
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .retain(|handle, _| !old.contains(handle));
        }
    }

    /// Ends every session of `window`, which is destroyed.
    pub(crate) fn end_window(&self, window: &str) {
        self.sessions().retain(|_, entry| entry.window != window);
    }

    /// Whether a page of `window`, or of any window, has a session.
    pub(crate) fn has_sessions(&self, window: Option<&str>) -> bool {
        self.sessions()
            .values()
            .any(|entry| window.is_none_or(|window| entry.window == window))
    }

    /// Asks every page of `window`, or of every window, to write what its
    /// hooks hold, and resolves once each has, or after [`HOLD`]: the
    /// window closes, or the app quits.
    pub(crate) fn closing(&self, window: Option<&str>) -> impl Future<Output = ()> + use<> {
        let closing = self.next_closing.fetch_add(1, Ordering::Relaxed) + 1;
        let waiting: Vec<Arc<Flushed>> = self
            .sessions()
            .values()
            .filter(|entry| window.is_none_or(|window| entry.window == window))
            .map(|entry| {
                // The task sends the ask between the session's answers
                // and events.
                let _ = entry.input.send(Input::Closing(closing));
                entry.flushed.clone()
            })
            .collect();
        async move {
            let all = async {
                for flushed in waiting {
                    loop {
                        let notified = flushed.notify.notified();
                        if flushed
                            .closings
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .contains(&closing)
                        {
                            break;
                        }
                        notified.await;
                    }
                }
            };
            let _ = tokio::time::timeout(HOLD, all).await;
        }
    }
}

/// Runs one session: its `open`, then its calls in order and its events,
/// until the page's session ends.
async fn run(
    mut bridge: Bridge,
    open: Vec<u8>,
    mut inputs: mpsc::UnboundedReceiver<Input>,
    sink: Sink,
    flushed: Arc<Flushed>,
) {
    let mut failed = false;
    for message in answer(&mut bridge, &open, &mut failed).await {
        sink(message);
    }
    let mut events = bridge.events();
    forward(&events, &sink);
    let mut next = 1;
    let mut pending: BTreeMap<u64, Input> = BTreeMap::new();
    loop {
        while let Some(input) = pending.remove(&next) {
            next += 1;
            match input {
                Input::Call(_, request) => {
                    // The events that waited, the answer, then the events
                    // that came while the call ran (NOC-1102).
                    for message in answer(&mut bridge, &request, &mut failed).await {
                        sink(message);
                    }
                    events = if failed { None } else { bridge.events() };
                    forward(&events, &sink);
                }
                Input::Closing(_) => {}
                Input::Flushed(_, closing) => {
                    flushed
                        .closings
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .insert(closing);
                    flushed.notify.notify_waiters();
                }
            }
        }
        let waiting = events.clone();
        tokio::select! {
            input = inputs.recv() => match input {
                None => break,
                Some(Input::Closing(closing)) => {
                    sink(cbor::encode(&Value::Map(BTreeMap::from([
                        (Key::Text("event".into()), Value::Text("closing".into())),
                        (Key::Text("closing".into()), Value::Unsigned(closing)),
                    ]))));
                }
                Some(input @ (Input::Call(seq, _) | Input::Flushed(seq, _))) => {
                    if seq >= next {
                        pending.insert(seq, input);
                    }
                }
            },
            () = wait(waiting) => forward(&events, &sink),
        }
    }
}

/// Resolves when `events` has a message, never without events.
async fn wait(events: Option<Events>) {
    match events {
        Some(events) if !events.is_closed() => events.wait().await,
        _ => std::future::pending().await,
    }
}

/// Sends the events waiting in `events`, in order.
fn forward(events: &Option<Events>, sink: &Sink) {
    if let Some(events) = events {
        for message in events.take() {
            sink(message);
        }
    }
}

/// The bridge's answer to `request`, with the events around it in the
/// order the page is to get them (`Bridge::handle_in_order`). A panic in
/// the core fails the call, and every later call of the session, with
/// `storageFailed` (RFC 0020, "What no longer applies from the browser").
async fn answer(bridge: &mut Bridge, request: &[u8], failed: &mut bool) -> Vec<Vec<u8>> {
    if !*failed {
        match CatchUnwind(Box::pin(bridge.handle_in_order(request))).await {
            Ok(messages) => return messages,
            Err(()) => *failed = true,
        }
    }
    let id = match cbor::decode(request) {
        Ok(Value::Map(map)) => match map.get(&Key::Text("id".into())) {
            Some(Value::Unsigned(id)) => *id,
            _ => 0,
        },
        _ => 0,
    };
    vec![cbor::encode(&Value::Map(BTreeMap::from([
        (Key::Text("id".into()), Value::Unsigned(id)),
        (
            Key::Text("error".into()),
            Value::Map(BTreeMap::from([
                (
                    Key::Text("code".into()),
                    Value::Text("storageFailed".into()),
                ),
                (
                    Key::Text("message".into()),
                    Value::Text(texts::CORE_FAILED.into()),
                ),
            ])),
        ),
    ])))]
}

/// A future that resolves with `Err` instead of unwinding when it panics.
struct CatchUnwind<F>(Pin<Box<F>>);

impl<F: Future> Future for CatchUnwind<F> {
    type Output = Result<F::Output, ()>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let inner = self.0.as_mut();
        match std::panic::catch_unwind(AssertUnwindSafe(|| inner.poll(cx))) {
            Ok(Poll::Ready(output)) => Poll::Ready(Ok(output)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(_) => Poll::Ready(Err(())),
        }
    }
}
