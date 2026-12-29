//! The app's functions across the bridge: they live with the app, on the
//! other side of the worker, so the database's function asks the SDK and
//! waits. Each ask gets a request number and goes out as an event; the
//! SDK's answer gives the waiting sync a text, or nothing when the app's
//! function failed. An answer to a request nobody waits for is ignored,
//! such as the late answer to a relay ask the sync stopped waiting for
//! after 30 s (NOC-572).
//!
//! - RFC 0015's admission ("In the SDK"): `{"event": "admission",
//!   "request": n, "identity": hex}`, answered by `admission.answer`
//!   `{"request": n, "admission": text | null}`.
//! - The relay URL (NOC-496), asked before each connect: `{"event":
//!   "relay", "request": n}`, answered by `relay.answer` `{"request": n,
//!   "relay": text | null}`.
//!
//! The asks belong to the database, and the database can have several
//! sessions (RFC 0020, "One database per name, shared by the windows"):
//! each kind of ask goes to the first session still open that gave a
//! function for it. When that session ends, the asks it has not answered
//! are declined, and the next such session gets the asks from then on. An
//! ask that no session has a function for is declined at once.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Waker};

use ncdb_core::cbor::Value;
use tokio::sync::oneshot;

use super::{Failed, entries, get, invalid};

/// The two kinds of ask.
pub(super) const ADMISSION: &str = "admission";
pub(super) const RELAY: &str = "relay";

/// The asks of one open database.
#[derive(Clone, Default)]
pub(super) struct Asks(Arc<Mutex<State>>);

struct State {
    /// The number of the last ask: from a random start in each core, so an
    /// answer to an ask of another core names none of this one (NOC-1076).
    next: u64,
    /// The asks' events not sent to a session yet, in order, by kind.
    queued: Vec<(&'static str, Value)>,
    /// The asks waiting for their answer, with the session each went to.
    waiting: BTreeMap<u64, (oneshot::Sender<Option<String>>, Option<u64>)>,
    /// The sessions with a function for a kind of ask, in the order they
    /// gave it: the first of each kind gets its asks.
    holders: Vec<(u64, &'static str)>,
    /// Who waits for the next queued ask, by session: the events' `wait`.
    wakers: BTreeMap<u64, Waker>,
}

impl Default for State {
    fn default() -> Self {
        State {
            next: super::start::random_start(),
            queued: Vec::new(),
            waiting: BTreeMap::new(),
            holders: Vec::new(),
            wakers: BTreeMap::new(),
        }
    }
}

impl State {
    fn holder(&self, kind: &str) -> Option<u64> {
        self.holders
            .iter()
            .find(|(_, held)| *held == kind)
            .map(|(session, _)| *session)
    }

    fn wake(&mut self) {
        for (kind, _) in &self.queued {
            if let Some(session) = self.holder(kind)
                && let Some(waker) = self.wakers.remove(&session)
            {
                waker.wake();
            }
        }
    }
}

impl Asks {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Queues the event `event`, with `fields` beside its request number,
    /// and gives what the SDK answers: nothing when no session has a
    /// function for it.
    fn ask(
        &self,
        event: &'static str,
        fields: Vec<(&str, Value)>,
    ) -> impl Future<Output = Option<String>> + use<> {
        let (answer, answered) = oneshot::channel();
        {
            let mut state = self.state();
            if state.holder(event).is_some() {
                state.next += 1;
                let request = state.next;
                let mut message = vec![
                    ("event", Value::Text(event.into())),
                    ("request", Value::Unsigned(request)),
                ];
                message.extend(fields);
                state.queued.push((event, entries(message)));
                state.waiting.insert(request, (answer, None));
                state.wake();
            } else {
                let _ = answer.send(None);
            }
        }
        async move { answered.await.ok().flatten() }
    }

    /// The database's admission function: it asks the SDK and waits.
    pub(super) fn fetch(&self) -> crate::admission::Fetch {
        let asks = self.clone();
        Arc::new(move |identity| {
            Box::pin(asks.ask(ADMISSION, vec![("identity", Value::Text(identity))]))
        })
    }

    /// The database's relay function: it asks the SDK and waits.
    pub(super) fn relay(&self) -> crate::relay::Given {
        let asks = self.clone();
        Arc::new(move || Box::pin(asks.ask(RELAY, Vec::new())))
    }

    /// The session `session` has a function for the asks of `kind`.
    pub(super) fn hold(&self, session: u64, kind: &'static str) {
        let mut state = self.state();
        state.holders.push((session, kind));
        state.wake();
    }

    /// The session `session` ended: the asks it was sent and did not
    /// answer are declined, and the next holder gets the asks queued. Only
    /// a native host's sessions end while their database stays open.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(super) fn leave(&self, session: u64) {
        let mut state = self.state();
        state.holders.retain(|(held, _)| *held != session);
        state.wakers.remove(&session);
        let sent: Vec<u64> = state
            .waiting
            .iter()
            .filter(|(_, (_, to))| *to == Some(session))
            .map(|(request, _)| *request)
            .collect();
        for request in sent {
            if let Some((waiting, _)) = state.waiting.remove(&request) {
                let _ = waiting.send(None);
            }
        }
        let orphans: Vec<usize> = (0..state.queued.len())
            .filter(|&i| state.holder(state.queued[i].0).is_none())
            .collect();
        for i in orphans.into_iter().rev() {
            let (_, event) = state.queued.remove(i);
            if let Some(Value::Unsigned(request)) = get(&event, "request")
                && let Some((waiting, _)) = state.waiting.remove(request)
            {
                let _ = waiting.send(None);
            }
        }
        state.wake();
    }

    /// The events of the asks queued for `session` since its last take.
    pub(super) fn take(&self, session: u64) -> Vec<Value> {
        let mut state = self.state();
        let mut taken = Vec::new();
        let mut kept = Vec::new();
        for (kind, event) in std::mem::take(&mut state.queued) {
            if state.holder(kind) == Some(session) {
                taken.push(event);
            } else {
                kept.push((kind, event));
            }
        }
        state.queued = kept;
        for event in &taken {
            if let Some(Value::Unsigned(request)) = get(event, "request")
                && let Some((_, to)) = state.waiting.get_mut(request)
            {
                *to = Some(session);
            }
        }
        taken
    }

    /// Whether an ask is queued for `session`; if not, `cx` is woken when
    /// one is.
    pub(super) fn changed(&self, session: u64, cx: &Context<'_>) -> bool {
        let mut state = self.state();
        if state
            .queued
            .iter()
            .any(|(kind, _)| state.holder(kind) == Some(session))
        {
            return true;
        }
        state.wakers.insert(session, cx.waker().clone());
        false
    }

    /// An answer `{"request": n, <name>: text | null}`, as
    /// `admission.answer` and `relay.answer` give it; `refused` is the
    /// message of one that is not. An answer to an ask sent to another
    /// session is ignored.
    pub(super) fn answer(
        &self,
        session: u64,
        args: &Value,
        name: &str,
        refused: &'static str,
    ) -> Result<Value, Failed> {
        let Some(Value::Unsigned(request)) = get(args, "request") else {
            return Err(invalid(refused));
        };
        let text = match get(args, name) {
            Some(Value::Text(text)) => Some(text.clone()),
            None | Some(Value::Null) => None,
            Some(_) => return Err(invalid(refused)),
        };
        let mut state = self.state();
        if state
            .waiting
            .get(request)
            .is_some_and(|(_, to)| *to == Some(session))
            && let Some((waiting, _)) = state.waiting.remove(request)
        {
            let _ = waiting.send(text);
        }
        Ok(Value::Null)
    }
}
