//! Stored-file calls that wait for the network, run on their own (NOC-853,
//! part 1; pm, 2026-12-29). The bridge answers one call at a time, so a
//! call that waited for the relay would hold back every call after it, as
//! pairing found ([`super::pairing`]). `files.keep`, and the next chunk of a
//! save that is not ready, answer `{"later": n}` at once and run on their
//! own, natively on one thread of the session's with its own runtime, so
//! that a save's connection, which belongs to the runtime that opened it,
//! lives from one chunk to the next, and in a browser on the worker's
//! executor; the result follows as the event
//! `{"event": "fileLater", "later": n, "ok": value}` or `{"event":
//! "fileLater", "later": n, "error": {"code": text, "message": text}}`.
//!
//! A job ends when its call does, when the database closes ([`Jobs::close`])
//! or when what it serves is given up, such as a save's reader that is
//! closed: it then drops its call, and with it the database the call held,
//! so a closed database is not kept open, nor syncing, by a load that
//! waits.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};

use ncdb_core::cbor::{self, Value};

use super::{Failed, entries};

/// The jobs of one open database: the next number, the results not sent
/// yet, and the wakers of the jobs that run, so that a close reaches them.
#[derive(Clone, Default)]
pub(super) struct Jobs(Arc<Mutex<State>>);

/// A job as the session's thread takes it.
#[cfg(not(target_arch = "wasm32"))]
type Job = Box<dyn FnOnce() -> std::pin::Pin<Box<dyn Future<Output = ()>>> + Send>;

struct State {
    /// Where the jobs run natively: the session's thread, started with the
    /// first job and ended when the database closes.
    #[cfg(not(target_arch = "wasm32"))]
    thread: Option<tokio::sync::mpsc::UnboundedSender<Job>>,
    next: u64,
    done: Vec<(u64, Result<Value, Failed>)>,
    /// The events' waker, woken when a result waits.
    events: Option<Waker>,
    /// Each running job's waker, by its number.
    running: BTreeMap<u64, Waker>,
    closed: bool,
}

impl Default for State {
    fn default() -> State {
        State {
            #[cfg(not(target_arch = "wasm32"))]
            thread: None,
            next: random_start(),
            done: Vec::new(),
            events: None,
            running: BTreeMap::new(),
            closed: false,
        }
    }
}

/// Where a core starts numbering its handles and its later calls: at
/// random below 2^48, so that a handle or a number of one core, which a
/// page kept across another tab's takeover, is unknown to the next core and
/// never names something there, and JavaScript holds each number exactly.
pub(super) fn random_start() -> u64 {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("the platform's secure random generator failed");
    u64::from_le_bytes(bytes) % (1 << 48)
}

/// `Send` natively, where jobs run on the session's thread; anything in a
/// browser, where they run on the worker's one executor.
#[cfg(not(target_arch = "wasm32"))]
pub(super) trait MaybeSend: Send {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Send> MaybeSend for T {}
#[cfg(target_arch = "wasm32")]
pub(super) trait MaybeSend {}
#[cfg(target_arch = "wasm32")]
impl<T> MaybeSend for T {}

/// A flag that gives up one job, such as a save whose reader was closed.
pub(super) type Cancel = Arc<AtomicBool>;

impl Jobs {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Starts the call `make` gives, given up when `cancel` is set, and
    /// answers `{"later": n}`.
    pub(super) fn start<F, Fut>(&self, cancel: Option<Cancel>, make: F) -> Value
    where
        F: FnOnce() -> Fut + MaybeSend + 'static,
        Fut: Future<Output = Result<Value, Failed>> + 'static,
    {
        let n = {
            let mut state = self.state();
            state.next += 1;
            state.next
        };
        let jobs = self.clone();
        let run = move || async move {
            let result = jobs
                .until(n, cancel.as_deref(), make())
                .await
                .unwrap_or_else(|| Err(closed()));
            jobs.finish(n, result);
        };
        if !self.spawn(run) {
            self.finish(n, Err(closed()));
        }
        entries([("later", Value::Unsigned(n))])
    }

    /// Runs the future `make` gives on the session's thread; whether it
    /// started.
    #[cfg(not(target_arch = "wasm32"))]
    fn spawn<F, Fut>(&self, make: F) -> bool
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = ()> + 'static,
    {
        let mut state = self.state();
        if state.closed {
            return false;
        }
        if state.thread.is_none() {
            let (sender, mut jobs) = tokio::sync::mpsc::unbounded_channel::<Job>();
            let started = std::thread::Builder::new()
                .name("nocentraldb-files".into())
                .spawn(move || {
                    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        return;
                    };
                    // Ends when the database closes and drops the sender;
                    // the jobs still running are dropped with the set.
                    let local = tokio::task::LocalSet::new();
                    local.block_on(&runtime, async {
                        while let Some(job) = jobs.recv().await {
                            tokio::task::spawn_local(job());
                        }
                    });
                });
            if started.is_err() {
                return false;
            }
            state.thread = Some(sender);
        }
        let job: Job = Box::new(move || Box::pin(make()));
        state
            .thread
            .as_ref()
            .is_some_and(|thread| thread.send(job).is_ok())
    }

    /// Runs the future `make` gives on the worker's executor.
    #[cfg(target_arch = "wasm32")]
    fn spawn<F, Fut>(&self, make: F) -> bool
    where
        F: FnOnce() -> Fut + 'static,
        Fut: Future<Output = ()> + 'static,
    {
        if self.state().closed {
            return false;
        }
        wasm_bindgen_futures::spawn_local(make());
        true
    }

    /// `call`'s result, or `None` once the database closed or `cancel` is
    /// set; either way the call is dropped when this returns.
    async fn until<T>(
        &self,
        n: u64,
        cancel: Option<&AtomicBool>,
        call: impl Future<Output = T>,
    ) -> Option<T> {
        let mut call = std::pin::pin!(call);
        let given_up = || cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire));
        std::future::poll_fn(|cx| {
            {
                let mut state = self.state();
                if state.closed || given_up() {
                    state.running.remove(&n);
                    return Poll::Ready(None);
                }
                state.running.insert(n, cx.waker().clone());
            }
            match call.as_mut().poll(cx) {
                Poll::Ready(value) => {
                    self.state().running.remove(&n);
                    Poll::Ready(Some(value))
                }
                Poll::Pending => Poll::Pending,
            }
        })
        .await
    }

    fn finish(&self, n: u64, result: Result<Value, Failed>) {
        let mut state = self.state();
        if state.closed {
            return;
        }
        state.done.push((n, result));
        if let Some(waker) = state.events.take() {
            waker.wake();
        }
    }

    /// Wakes every running job, so that one whose `cancel` was set ends.
    pub(super) fn wake(&self) {
        let running: Vec<Waker> = self.state().running.values().cloned().collect();
        for waker in running {
            waker.wake();
        }
    }

    /// Ends every job, as the database closes.
    pub(super) fn close(&self) {
        let running: Vec<Waker> = {
            let mut state = self.state();
            state.closed = true;
            state.done.clear();
            #[cfg(not(target_arch = "wasm32"))]
            {
                state.thread = None;
            }
            std::mem::take(&mut state.running).into_values().collect()
        };
        for waker in running {
            waker.wake();
        }
    }

    /// The `fileLater` events since the last take.
    pub(super) fn take(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.state().done)
            .into_iter()
            .map(|(n, result)| {
                let mut pairs = vec![
                    ("event", Value::Text("fileLater".into())),
                    ("later", Value::Unsigned(n)),
                ];
                match result {
                    Ok(value) => pairs.push(("ok", value)),
                    Err(failed) => pairs.push(("error", super::error_of(&failed))),
                }
                cbor::encode(&entries(pairs))
            })
            .collect()
    }

    /// Whether a result waits; wakes `waker` when the next one does.
    pub(super) fn changed(&self, waker: &Waker) -> bool {
        let mut state = self.state();
        if !state.done.is_empty() {
            return true;
        }
        state.events = Some(waker.clone());
        false
    }
}

/// What a job that the database's close ended answers, if anyone listens.
fn closed() -> Failed {
    Failed::new("closed", "the database is not open")
}
