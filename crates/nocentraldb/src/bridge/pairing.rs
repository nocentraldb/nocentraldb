//! Pairing without a scan through the bridge (RFC 0019, "In the SDK";
//! NOC-732). The bridge answers its calls one at a time, so a call that
//! waits for the relay would hold back every call after it. Each such call
//! answers `{"later": n}` at once and runs on its own
//! (`crate::mailbox::spawn`); its result follows as the event `{"event":
//! "later", "later": n, "ok": value}` or `{"event": "later", "later": n,
//! "error": {"code": text, "message": text}}`.
//!
//! - `account.requestPairing` `{"identity": text}`, later `{"request": n,
//!   "until": ms, "fingerprint": text, "fingerprintWords": [text]}`, where
//!   `request` is the handle of the next two calls.
//! - `account.waitForPairing` `{"identity": text}`, later `{"request": n,
//!   "until": ms}`: the one-scan way's wait (NOC-733), with a handle of the
//!   same kind as a request's.
//! - `account.pairingCompleted` `{"request": n}`, later `{"notices":
//!   [notice], "identity": text, "origin": "paired"}`, as
//!   `account.completePairing` answers, for a request or a wait.
//! - `account.withdrawPairing` `{"request": n}`, later `null`.
//! - `account.pairThroughRelay` `{"kind": "device" | "agent", "invitation":
//!   text}`, on a device of the account, later `{"added": [{"space": id,
//!   "notice": notice}], "askAdmins": [id]}`, as `account.acceptPairing`.
//! - `account.followPairingRequests` `{}` answers the open requests, `[{"request":
//!   id, "kind": "device" | "agent", "member": id, "fingerprint": text,
//!   "fingerprintWords": [text], "postedAt": ms, "until": ms}]`, with the
//!   request id as 32 hexadecimal digits and the requesting member's id as
//!   64 (NOC-983), and from then on the event
//!   `{"event": "pairingRequests", "requests": [...]}` whenever they
//!   change. The device follows the mailbox until
//!   `account.unfollowPairingRequests` `{}`, which answers `null`, or the
//!   database closes.
//! - `account.acceptPairing` `{"request": id, "answers": [{"position": n,
//!   "word": text}; 2]}`, later `{"added": [{"space": id, "notice":
//!   notice}], "askAdmins": [id]}`; `account.declinePairing` `{"request":
//!   id}`, later `null`.
//!
//! The TypeScript SDK picks the two positions it asks for.

use std::collections::BTreeMap;
use std::future::Future;
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::task::Waker;

use ncdb_core::cbor::{self, Value};

use super::account::{identity, origin, space_ids, spaces_with_notices};
use super::members::notice_of;
use super::{Failed, entries, get, invalid, text, words};
use crate::db::Db;
use crate::mailbox::{self, Following, IncomingPairing, PairingRequest, PairingWait};
use crate::pairing::PairKind;
use crate::sync::Watch;

/// The calls of this module.
pub(super) const CALLS: [&str; 9] = [
    "account.requestPairing",
    "account.waitForPairing",
    "account.pairThroughRelay",
    "account.pairingCompleted",
    "account.withdrawPairing",
    "account.followPairingRequests",
    "account.unfollowPairingRequests",
    "account.acceptPairing",
    "account.declinePairing",
];

/// What the bridge keeps of pairing through the mailbox, shared with the
/// events and with the calls that run on their own.
#[derive(Clone, Default)]
pub(crate) struct Pairing {
    later: Arc<Mutex<Later>>,
    /// The requests and waits this database posted, by the handle
    /// `requestPairing` or `waitForPairing` gave.
    requests: Arc<Mutex<BTreeMap<u64, Arc<Held>>>>,
    /// The open requests of the mailbox, while the SDK follows them.
    followed: Arc<Mutex<Option<Followed>>>,
    /// Set when the session closes its database: the calls that wait for
    /// the other side end then, and with them the handles of the database
    /// they hold (NOC-1060).
    closed: Arc<Closed>,
}

/// Whether the session closed its database, and the calls that wait for
/// it.
#[derive(Default)]
struct Closed {
    flag: std::sync::atomic::AtomicBool,
    notify: tokio::sync::Notify,
}

impl Closed {
    /// Resolves once the session closed its database.
    async fn wait(&self) {
        let notified = self.notify.notified();
        if self.flag.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        notified.await;
    }
}

/// A request or a wait this database posted.
enum Held {
    Request(PairingRequest),
    Wait(PairingWait),
}

impl Held {
    /// The pairing's notices once a device of the account answered, or
    /// `None` when `stop` resolves while the request is still open.
    async fn completed_unless(
        &self,
        stop: impl Future<Output = ()>,
    ) -> Option<Result<Vec<crate::members::Notice>, crate::Error>> {
        match self {
            Held::Request(request) => request.completed_unless(stop).await,
            Held::Wait(wait) => wait.completed_unless(stop).await,
        }
    }

    async fn withdraw(&self) -> Result<(), crate::Error> {
        match self {
            Held::Request(request) => request.withdraw().await,
            Held::Wait(wait) => wait.withdraw().await,
        }
    }
}

/// The calls that run on their own: the last number, and the results not
/// taken yet. The numbers start at random in each core, so a request handle
/// of another core names no request of this one (NOC-1076).
struct Later {
    next: u64,
    done: Vec<(u64, Result<Value, Failed>)>,
    waker: Option<Waker>,
}

impl Default for Later {
    fn default() -> Self {
        Later {
            next: super::start::random_start(),
            done: Vec::new(),
            waker: None,
        }
    }
}

/// The open requests, followed.
struct Followed {
    watch: Watch<Vec<mailbox::Received>>,
    #[allow(dead_code)]
    following: Following,
}

fn guard<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Pairing {
    /// The session closes its database: the calls that wait for the other
    /// side end, and the requests and waits it posted and the open requests
    /// it follows are let go, each with the handle of the database it
    /// holds. A request stays open at the relay until it lapses. A call
    /// that acts, such as `acceptPairing` or `pairThroughRelay`, runs to
    /// its end, and so does a `pairingCompleted` whose answer arrived.
    pub(super) fn close(&self) {
        self.closed
            .flag
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.closed.notify.notify_waiters();
        guard(&self.requests).clear();
        guard(&self.followed).take();
    }

    /// Starts the call `make` gives with its number, which runs to its end
    /// also when the session closes its database, and answers `{"later":
    /// n}`. A call that acts takes it: once the relay may have taken its
    /// message, its work finishes, as the add of a device the relay
    /// answered for must (NOC-1060).
    fn start<F, Fut>(&self, make: F) -> Value
    where
        F: FnOnce(u64) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Value, Failed>> + 'static,
    {
        self.started(move |n, _| async move { Some(make(n).await) })
    }

    /// Starts the call `make` gives with its number, which ends when the
    /// session closes its database, and answers `{"later": n}`. A call that
    /// only waits for the other side takes it: it holds the database, which
    /// would otherwise stay open, and keep syncing, until the request
    /// lapses 10 minutes later (NOC-1060).
    fn start_waiting<F, Fut>(&self, make: F) -> Value
    where
        F: FnOnce(u64) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Value, Failed>> + 'static,
    {
        self.started(move |n, closed| async move {
            tokio::select! {
                result = make(n) => Some(result),
                () = closed.wait() => None,
            }
        })
    }

    /// Starts the call `make` gives with its number and the signal of the
    /// session's close, and answers `{"later": n}`. A call that gives
    /// `None` ended at the close: the session took its database's events
    /// with it, so no result is left for anyone.
    fn started<F, Fut>(&self, make: F) -> Value
    where
        F: FnOnce(u64, Arc<Closed>) -> Fut + Send + 'static,
        Fut: Future<Output = Option<Result<Value, Failed>>> + 'static,
    {
        let n = {
            let mut later = guard(&self.later);
            later.next += 1;
            later.next
        };
        let done = self.later.clone();
        let finish = move |result| {
            let mut later = guard(&done);
            later.done.push((n, result));
            if let Some(waker) = later.waker.take() {
                waker.wake();
            }
        };
        let finished = finish.clone();
        let closed = self.closed.clone();
        let started = mailbox::spawn(move || async move {
            if let Some(result) = make(n, closed).await {
                finished(result);
            }
        });
        if !started {
            finish(Err(invalid(crate::texts::bridge::PAIRING_NOT_STARTED)));
        }
        entries([("later", Value::Unsigned(n))])
    }

    /// The events since the last take: each finished call, then the open
    /// requests when they changed.
    pub(super) fn take(&self) -> Vec<Vec<u8>> {
        let done = std::mem::take(&mut guard(&self.later).done);
        let mut messages: Vec<Vec<u8>> = done
            .into_iter()
            .map(|(n, result)| {
                let mut pairs = vec![
                    ("event", Value::Text("later".into())),
                    ("later", Value::Unsigned(n)),
                ];
                match result {
                    Ok(value) => pairs.push(("ok", value)),
                    Err(Failed(code, message, _)) => pairs.push((
                        "error",
                        entries([
                            ("code", Value::Text(code)),
                            ("message", Value::Text(message)),
                        ]),
                    )),
                }
                cbor::encode(&entries(pairs))
            })
            .collect();
        if let Some(followed) = guard(&self.followed).as_mut()
            && let Some(open) = followed.watch.take()
        {
            messages.push(cbor::encode(&entries([
                ("event", Value::Text("pairingRequests".into())),
                ("requests", listed(&followed.following, open)),
            ])));
        }
        messages
    }

    /// Whether an event waits to be taken; wakes `waker` on the next one.
    pub(super) fn changed(&self, waker: &Waker) -> bool {
        let mut later = guard(&self.later);
        later.waker = Some(waker.clone());
        if !later.done.is_empty() {
            return true;
        }
        drop(later);
        guard(&self.followed)
            .as_ref()
            .is_some_and(|followed| followed.watch.changed(waker))
    }
}

/// The open requests as the bridge sends them.
fn listed(following: &Following, open: Vec<mailbox::Received>) -> Value {
    Value::Array(
        mailbox::listed(following.inner(), open)
            .iter()
            .map(request_value)
            .collect(),
    )
}

fn request_value(request: &IncomingPairing) -> Value {
    let kind = match request.kind() {
        PairKind::Device => "device",
        PairKind::Agent => "agent",
    };
    let millis = |at: crate::Timestamp| Value::Unsigned(at.as_millis().max(0) as u64);
    entries([
        ("request", Value::Text(hex(&request.id()))),
        ("kind", Value::Text(kind.into())),
        ("member", Value::Text(request.member_id().to_string())),
        (
            "fingerprint",
            Value::Text(request.fingerprint().to_string()),
        ),
        ("fingerprintWords", words(&request.fingerprint())),
        ("postedAt", millis(request.posted_at())),
        ("until", millis(request.until())),
    ])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The request id of `args`, 32 hexadecimal digits.
fn request_id(args: &Value) -> Result<[u8; 16], Failed> {
    let not_one = || invalid(crate::texts::bridge::NOT_APAIRING_REQUEST_ID);
    let given = text(args, "request")?;
    if given.len() != 32 || !given.is_ascii() {
        return Err(not_one());
    }
    let mut id = [0u8; 16];
    for (i, byte) in id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&given[2 * i..2 * i + 2], 16).map_err(|_| not_one())?;
    }
    Ok(id)
}

/// The handle of a request or a wait this database posted.
fn handle(pairing: &Pairing, args: &Value) -> Result<Arc<Held>, Failed> {
    let missing = || invalid(crate::texts::bridge::NO_PAIRING_REQUEST);
    let Some(Value::Unsigned(n)) = get(args, "request") else {
        return Err(missing());
    };
    guard(&pairing.requests).get(n).cloned().ok_or_else(missing)
}

/// The two answers of `account.acceptPairing`, each at its position.
fn answers(args: &Value) -> Result<[(usize, String); 2], Failed> {
    let wrong = || invalid(crate::texts::bridge::PAIRING_ANSWERS);
    let given = match get(args, "answers") {
        Some(Value::Array(given)) if given.len() == 2 => given,
        _ => return Err(wrong()),
    };
    let one = |answer: &Value| -> Result<(usize, String), Failed> {
        let position = match get(answer, "position") {
            Some(Value::Unsigned(n)) if (1..=32).contains(n) => *n as usize,
            _ => return Err(wrong()),
        };
        match get(answer, "word") {
            Some(Value::Text(word)) => Ok((position, word.clone())),
            _ => Err(wrong()),
        }
    };
    let answers = [one(&given[0])?, one(&given[1])?];
    if answers[0].0 == answers[1].0 {
        return Err(wrong());
    }
    Ok(answers)
}

/// Answers one call of [`CALLS`].
pub(super) fn call(db: &Db, pairing: &Pairing, name: &str, args: &Value) -> Result<Value, Failed> {
    let db = db.clone();
    match name {
        "account.requestPairing" => {
            let identity = text(args, "identity")?.to_owned();
            let requests = pairing.requests.clone();
            Ok(pairing.start_waiting(move |n| async move {
                let request = db.account().request_pairing(&identity).await?;
                let fingerprint = request.fingerprint();
                let until = request.until().as_millis().max(0) as u64;
                guard(&requests).insert(n, Arc::new(Held::Request(request)));
                Ok(entries([
                    ("request", Value::Unsigned(n)),
                    ("until", Value::Unsigned(until)),
                    ("fingerprint", Value::Text(fingerprint.to_string())),
                    ("fingerprintWords", words(&fingerprint)),
                ]))
            }))
        }
        "account.waitForPairing" => {
            let identity = text(args, "identity")?.to_owned();
            let requests = pairing.requests.clone();
            Ok(pairing.start_waiting(move |n| async move {
                let wait = db.account().wait_for_pairing(&identity).await?;
                let until = wait.until().as_millis().max(0) as u64;
                guard(&requests).insert(n, Arc::new(Held::Wait(wait)));
                Ok(entries([
                    ("request", Value::Unsigned(n)),
                    ("until", Value::Unsigned(until)),
                ]))
            }))
        }
        "account.pairThroughRelay" => {
            let kind = super::account::kind(args)?;
            let invitation = crate::members::Invitation::from_str(text(args, "invitation")?)?;
            Ok(pairing.start(move |_| async move {
                let paired = db.account().pair_through_relay(kind, &invitation).await?;
                Ok(entries([
                    ("added", spaces_with_notices(paired.added)),
                    ("askAdmins", space_ids(&paired.ask_admins)),
                ]))
            }))
        }
        "account.pairingCompleted" => {
            let request = handle(pairing, args)?;
            // It ends at the close only while the request is open: an
            // answer that arrived completes the pairing (NOC-1060).
            Ok(pairing.started(move |_, closed| async move {
                let notices = match request.completed_unless(closed.wait()).await? {
                    Ok(notices) => notices,
                    Err(error) => return Some(Err(error.into())),
                };
                Some(Ok(entries([
                    (
                        "notices",
                        Value::Array(notices.into_iter().map(notice_of).collect()),
                    ),
                    ("identity", identity(&db)),
                    ("origin", origin(&db)),
                ])))
            }))
        }
        "account.withdrawPairing" => {
            let request = handle(pairing, args)?;
            Ok(pairing.start(move |_| async move {
                request.withdraw().await?;
                Ok(Value::Null)
            }))
        }
        "account.followPairingRequests" => {
            db.account().pairing_requests()?;
            let following = Following::new(&db.inner);
            let (open, watch) = crate::sync::watch(&db.inner, mailbox::open);
            let value = listed(&following, open);
            *guard(&pairing.followed) = Some(Followed { watch, following });
            Ok(value)
        }
        "account.unfollowPairingRequests" => {
            *guard(&pairing.followed) = None;
            Ok(Value::Null)
        }
        "account.acceptPairing" => {
            let id = request_id(args)?;
            let answers = answers(args)?;
            Ok(pairing.start(move |_| async move {
                let positions = [answers[0].0, answers[1].0];
                let request =
                    IncomingPairing::find(&db.inner, id, positions).ok_or_else(expired)?;
                let paired = request
                    .accept_at([
                        (answers[0].0, answers[0].1.as_str()),
                        (answers[1].0, answers[1].1.as_str()),
                    ])
                    .await?;
                Ok(entries([
                    ("added", spaces_with_notices(paired.added)),
                    ("askAdmins", space_ids(&paired.ask_admins)),
                ]))
            }))
        }
        _ => {
            let id = request_id(args)?;
            Ok(pairing.start(move |_| async move {
                let request = IncomingPairing::find(&db.inner, id, [1, 2]).ok_or_else(expired)?;
                request.decline().await?;
                Ok(Value::Null)
            }))
        }
    }
}

/// A request that is no longer open.
fn expired() -> Failed {
    crate::error::Error::new(
        crate::error::ErrorCode::PairingExpired,
        crate::texts::error::PAIRING_EXPIRED,
    )
    .into()
}
