//! Pairing through the account's pairing mailbox at the relay (RFC 0019,
//! "A pairing mailbox per account" and "In the SDK").
//!
//! The sync session carries the mailbox's messages: the app's calls queue
//! a [`Message`] in [`State`] and wait for the relay's answer, and the
//! session hands what the relay sends on its own, a request, a closed
//! request or an answer, to [`live`]. The device of the account follows
//! the mailbox while the app follows [`PairingRequests`], and the session
//! follows it again after a reconnect; a new device asks after its own
//! request with `pairing-status` after a reconnect, and when its 10
//! minutes are over.
//!
//! The account's device keeps a request it challenged in the member's
//! SQLite file (`pairing_challenges`): the sealed request and the
//! invitation it held then, the positions and the wrong answers. A request
//! that arrives again under that id with other sealed bytes is ignored, and
//! one whose record cannot be read is declined (RFC 0019, "The challenge").
//!
//! `request` is the new device's side, `incoming` the account device's.
//! The state, the queue and following the mailbox are shared with the
//! one-scan way (NOC-733), which adds a wait and a sent answer.

mod closed;
mod incoming;
mod pending;
mod request;
mod scanned;
mod wait;
mod word_list;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use ncdb_core::mailbox::{self as core, MailboxKey, MailboxRecord};
use ncdb_core::membership::MemberKind;
use tokio::sync::{Notify, oneshot, watch};

use crate::db::{Inner, lock};
use crate::error::{Error, ErrorCode};
use crate::handle::Shared;
use crate::keys;
use crate::members::Invitation;
use crate::members::invitation::Form;
use crate::pairing::PairKind;
use crate::sync::time::Instant;
use crate::sync::wire::{self, Answer};

#[cfg(any(test, feature = "bridge"))]
pub(crate) use closed::{Closed, ended};
pub(crate) use incoming::{Following, listed, open};
pub use incoming::{IncomingPairing, PairedThroughRelay, PairingRequests};
pub use request::{PairingChallenge, PairingRequest};
pub use wait::PairingWait;
pub use word_list::fingerprint_word_list;

/// How long a request lives at the relay: 10 minutes (RFC 0019, "How long
/// a request lives"). The tests shorten it.
const LIFETIME: Duration = Duration::from_secs(10 * 60);

/// What a database that syncs keeps of the pairing mailbox.
pub(crate) struct State {
    /// The messages that wait to be sent, oldest first.
    pub(crate) queue: VecDeque<Command>,
    /// Wakes the session when a message is queued or the followers change.
    pub(crate) wake: Arc<Notify>,
    /// How many followers of [`PairingRequests`] the app holds: the device
    /// follows the mailbox while there is one.
    pub(crate) followers: usize,
    /// The open requests the relay sent this device while it follows, by
    /// request id; each opened and checked.
    pub(crate) incoming: BTreeMap<[u8; 16], Received>,
    /// The requests this device sent a challenge for and the relay has not
    /// answered yet.
    pub(crate) challenging: BTreeSet<[u8; 16]>,
    /// The requests whose challenge the relay took from this device: from
    /// its answer to the challenge, or, after a restart, from the replay of
    /// the challenged request, which only its challenger receives. `accept`
    /// checks only these.
    pub(crate) taken: BTreeSet<[u8; 16]>,
    /// Why the requests this device was shown closed, as the relay's
    /// `pairing-closed` gave it: the last few, while it follows.
    pub(crate) closed: closed::Reasons,
    /// This database's own open request, while it waits to be paired.
    pub(crate) outgoing: Option<Outgoing>,
    /// How long after it was posted a request is asked after: 10 minutes,
    /// which the tests change.
    pub(crate) lifetime: Duration,
}

impl State {
    pub(crate) fn new() -> State {
        State {
            queue: VecDeque::new(),
            wake: Arc::new(Notify::new()),
            followers: 0,
            incoming: BTreeMap::new(),
            challenging: BTreeSet::new(),
            taken: BTreeSet::new(),
            closed: closed::Reasons::default(),
            outgoing: None,
            lifetime: LIFETIME,
        }
    }
}

/// A message for the relay, and where its answer goes.
pub(crate) struct Command {
    pub(crate) message: Message,
    pub(crate) reply: oneshot::Sender<Answer>,
}

/// A pairing message a member sends, without its request id, which the
/// session gives it.
#[derive(Clone)]
pub(crate) enum Message {
    Mailbox {
        identity: [u8; 32],
    },
    RequestPairing {
        identity: [u8; 32],
        sealed: Vec<u8>,
    },
    WaitPairing {
        identity: [u8; 32],
    },
    SendPairing {
        member: [u8; 32],
        sealed: Vec<u8>,
    },
    Answer {
        id: [u8; 16],
        sealed: Option<Vec<u8>>,
    },
    Challenge {
        id: [u8; 16],
        positions: [u8; 2],
    },
    Status {
        id: [u8; 16],
    },
    Withdraw {
        id: [u8; 16],
    },
}

impl Message {
    /// The message's bytes, with the request id `req`.
    pub(crate) fn encode(&self, req: u64) -> Vec<u8> {
        use wire::pairing as w;
        match self {
            Message::Mailbox { identity } => w::mailbox(req, identity),
            Message::RequestPairing { identity, sealed } => {
                w::request_pairing(req, identity, sealed)
            }
            Message::WaitPairing { identity } => w::wait_pairing(req, identity),
            Message::SendPairing { member, sealed } => w::send_pairing(req, member, sealed),
            Message::Answer { id, sealed } => w::answer_pairing(req, id, sealed.as_deref()),
            Message::Challenge { id, positions } => w::challenge_pairing(req, id, *positions),
            Message::Status { id } => w::pairing_status(req, id),
            Message::Withdraw { id } => w::withdraw_pairing(req, id),
        }
    }
}

impl Message {
    /// Whether the relay takes the message only from a connection that
    /// follows the mailbox, once it confirmed the follow: an answer in the
    /// one-scan way (RFC 0019, "In the protocol").
    pub(crate) fn needs_follow(&self) -> bool {
        matches!(self, Message::SendPairing { .. })
    }
}

/// An open request the relay sent, opened with the mailbox key: the
/// invitation it holds belongs to the member that posted it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Received {
    pub(crate) id: [u8; 16],
    pub(crate) posted_at: u64,
    pub(crate) until: u64,
    pub(crate) kind: PairKind,
    pub(crate) invitation: Invitation,
    /// The sealed request, which a challenge keeps beside the invitation.
    pub(crate) sealed: Vec<u8>,
}

/// The open requests hold no reading of the clock: their times are the
/// relay's, as it sent them.
impl crate::sync::Same for Vec<Received> {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

/// This database's own open request.
pub(crate) struct Outgoing {
    pub(crate) id: [u8; 16],
    /// When the database asks the relay after it, if nothing came before.
    pub(crate) deadline: Instant,
    /// What became of it, once something did.
    pub(crate) outcome: watch::Sender<Option<Outcome>>,
    /// The positions a device of the account drew for it, once it did.
    pub(crate) challenge: watch::Sender<Option<[u8; 2]>>,
}

/// What became of a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// A device of the account answered it: the sealed answer.
    Answered(Vec<u8>),
    /// A device of the account declined it.
    Declined,
    /// It lapsed, by the relay's clock.
    Lapsed,
    /// This database withdrew it.
    Withdrawn,
}

/// The mailbox state of the database `inner`, or `NotAllowed` for a
/// database that syncs with no relay.
fn state(inner: &mut Inner) -> Result<&mut State, Error> {
    match inner.sync.as_mut() {
        Some(sync) => Ok(&mut sync.mailbox),
        None => Err(Error::new(
            ErrorCode::NotAllowed,
            crate::texts::error::PAIRING_NEEDS_RELAY,
        )),
    }
}

/// Sends `message` to the relay and gives its answer. While no session is
/// connected the message waits in the queue; one that a lost connection
/// took with it is queued again.
pub(crate) async fn ask(db: &Shared, message: Message) -> Result<Answer, Error> {
    loop {
        let receiver = {
            let mut inner = lock(db);
            let state = state(&mut inner)?;
            let (reply, receiver) = oneshot::channel();
            state.queue.push_back(Command {
                message: message.clone(),
                reply,
            });
            state.wake.notify_one();
            receiver
        };
        if let Ok(answer) = receiver.await {
            return Ok(answer);
        }
    }
}

/// Whether the device should follow the mailbox: the app follows the
/// requests, and the device holds the account key.
pub(crate) fn wants_to_follow(inner: &Inner) -> bool {
    let followed = inner
        .sync
        .as_ref()
        .is_some_and(|sync| sync.mailbox.followers > 0);
    followed
        && inner.kind == MemberKind::Device
        && matches!(inner.account, keys::Account::Holds { .. })
}

/// The certificate and the mailbox record a device shows to follow the
/// mailbox, as the canonical bytes of their maps; `None` without the
/// account key.
pub(crate) fn follow(inner: &Inner) -> Option<(Vec<u8>, Vec<u8>)> {
    let keys::Account::Holds { key, statement } = &inner.account else {
        return None;
    };
    let member = inner.member.key().id();
    let certificate = inner.account.certificate(member, MemberKind::Device)?;
    let record = MailboxRecord::sign(key, statement.clone());
    Some((certificate.encode(), record.encode()))
}

/// Forgets the requests the device received: it no longer follows, or
/// follows anew, and the relay sends every open one again. The challenges
/// it keeps of requests that lapsed by this device's clock go too.
pub(crate) fn forget_incoming(inner: &mut Inner) {
    let _ = inner
        .view
        .forget_lapsed_pairing_challenges(crate::clock::now_millis());
    if let Some(sync) = inner.sync.as_mut() {
        sync.mailbox.closed.clear();
    }
    if let Some(sync) = inner.sync.as_mut()
        && !sync.mailbox.incoming.is_empty()
    {
        sync.mailbox.incoming.clear();
        inner.status.notify();
    }
}

/// The id of this database's own open request, which a new session asks
/// after.
pub(crate) fn outgoing(inner: &Inner) -> Option<[u8; 16]> {
    let sync = inner.sync.as_ref()?;
    let outgoing = sync.mailbox.outgoing.as_ref()?;
    outgoing.outcome.borrow().is_none().then_some(outgoing.id)
}

/// Records the positions a device of the account drew for this database's
/// own request `id`, from a live `pairing-challenge` or `pairing-status`.
fn challenged(inner: &mut Inner, id: [u8; 16], positions: [u8; 2]) {
    if let Some(sync) = inner.sync.as_mut()
        && let Some(outgoing) = &sync.mailbox.outgoing
        && outgoing.id == id
    {
        outgoing.challenge.send_if_modified(|now| match now {
            None => {
                *now = Some(positions);
                true
            }
            Some(_) => false,
        });
    }
}

/// Records what became of this database's own request `id`, from the
/// relay's answer to `pairing-status` or a live `pairing-answer`.
pub(crate) fn settle(inner: &mut Inner, id: [u8; 16], answer: &Answer) {
    if let Answer::PairingPosted {
        positions: Some(positions),
        ..
    } = answer
    {
        challenged(inner, id, *positions);
    }
    let outcome = match answer {
        Answer::PairingReply {
            sealed: Some(sealed),
            ..
        } => Outcome::Answered(sealed.clone()),
        Answer::PairingReply { sealed: None, .. } => Outcome::Declined,
        // Only this database withdraws its own request, and it records
        // that itself: one the relay no longer holds otherwise lapsed.
        Answer::Error { code, .. } if code == "unknown_request" => Outcome::Lapsed,
        _ => return,
    };
    record(inner, id, outcome);
}

/// Records what became of this database's own request `id`, unless it
/// knows already.
pub(crate) fn record(inner: &mut Inner, id: [u8; 16], outcome: Outcome) {
    if let Some(sync) = inner.sync.as_mut()
        && let Some(outgoing) = &sync.mailbox.outgoing
        && outgoing.id == id
    {
        outgoing.outcome.send_if_modified(|now| match now {
            None => {
                *now = Some(outcome);
                true
            }
            Some(_) => false,
        });
    }
}

/// Handles a pairing message the relay sent on its own: a request to a
/// device that follows, a closed request, or the answer to this
/// database's own request.
pub(crate) fn live(inner: &mut Inner, answer: Answer) {
    match answer {
        Answer::PairingRequest {
            id,
            member,
            posted_at,
            until,
            sealed,
        } => received(inner, id, member, posted_at, until, &sealed),
        Answer::PairingClosed { id, reason } => {
            forget_closed(inner, id);
            if let Some(sync) = inner.sync.as_mut()
                && sync.mailbox.incoming.remove(&id).is_some()
            {
                sync.mailbox.closed.keep(id, &reason);
                inner.status.notify();
            }
        }
        Answer::PairingChallenge { id, positions } => challenged(inner, id, positions),
        Answer::PairingReply { id, .. } => settle(inner, id, &answer),
        _ => {}
    }
}

/// A request the relay sent: opened with the mailbox key, checked, and
/// listed. One that names another member than the one that posted it, or
/// holds an invitation pairing does not take, is declined and never shown
/// (RFC 0019, "The request and the answer"). One that does not open, as
/// one sealed to an older account key, is not shown either.
fn received(
    inner: &mut Inner,
    id: [u8; 16],
    member: [u8; 32],
    posted_at: u64,
    until: u64,
    sealed: &[u8],
) {
    let keys::Account::Holds { key, statement } = &inner.account else {
        return;
    };
    // A request this device challenged reads from what it kept then: the
    // same bytes again are the request it challenged, other bytes under
    // that id are ignored, and a record it cannot read declines it.
    let bytes = match inner.view.pairing_challenge(id) {
        Ok(Some(kept)) if kept.sealed != sealed => return,
        Ok(Some(kept)) => {
            if let Some(sync) = inner.sync.as_mut()
                && !sync.mailbox.challenging.contains(&id)
            {
                sync.mailbox.taken.insert(id);
            }
            Ok(kept.invitation)
        }
        Ok(None) => core::open_request(
            &MailboxKey::derive(key),
            &statement.recovery_key,
            statement.number,
            sealed,
        )
        .map_err(|_| ()),
        Err(_) => {
            forget_challenge(inner, id);
            decline_unseen(inner, id);
            return;
        }
    };
    let Ok(bytes) = bytes else { return };
    let invitation = Invitation::read(&bytes).ok();
    let kind = invitation.as_ref().and_then(|invitation| {
        let kind = match &invitation.form {
            Form::Waiting(MemberKind::Device) => PairKind::Device,
            Form::Waiting(MemberKind::Agent) => PairKind::Agent,
            Form::Certified(certificate) if certificate.kind == MemberKind::Device => {
                PairKind::Device
            }
            _ => return None,
        };
        (invitation.key.id().0 == member).then_some(kind)
    });
    let Some(sync) = inner.sync.as_mut() else {
        return;
    };
    match (invitation, kind) {
        (Some(invitation), Some(kind)) => {
            sync.mailbox.incoming.insert(
                id,
                Received {
                    id,
                    posted_at,
                    until,
                    kind,
                    invitation,
                    sealed: sealed.to_vec(),
                },
            );
            inner.status.notify();
        }
        _ => {
            forget_challenge(inner, id);
            decline_unseen(inner, id);
        }
    }
}

/// Forgets what this device kept of its challenge of the request `id`,
/// once the request closed or its record cannot be used.
pub(super) fn forget_challenge(inner: &mut Inner, id: [u8; 16]) {
    let _ = inner.view.forget_pairing_challenge(id);
    if let Some(sync) = inner.sync.as_mut() {
        sync.mailbox.challenging.remove(&id);
        sync.mailbox.taken.remove(&id);
    }
}

/// Forgets what this device kept of its challenge of the closed request
/// `id`, unless it answered it: the add it owes the new member then stays
/// until it succeeds (pm, 2026-12-19, NOC-935).
fn forget_closed(inner: &mut Inner, id: [u8; 16]) {
    let owed = inner
        .view
        .answered_pairings()
        .is_ok_and(|owed| owed.iter().any(|(answered, _)| *answered == id));
    if !owed {
        let _ = inner.view.forget_pairing_challenge(id);
    }
    if let Some(sync) = inner.sync.as_mut() {
        sync.mailbox.challenging.remove(&id);
        sync.mailbox.taken.remove(&id);
    }
}

/// Declines the request `id` without showing it: nobody waits for the
/// relay's answer to the decline.
pub(super) fn decline_unseen(inner: &mut Inner, id: [u8; 16]) {
    if let Some(sync) = inner.sync.as_mut() {
        let (reply, _) = oneshot::channel();
        sync.mailbox.queue.push_back(Command {
            message: Message::Answer { id, sealed: None },
            reply,
        });
        sync.mailbox.wake.notify_one();
    }
}

/// RFC 0007's code for bytes of the wrong shape, which an answer of
/// another type than the call expects is taken for.
const MALFORMED: &str = "malformed";

/// [`refused`] for the request `id` an account's device was shown: one no
/// longer open gets the reason the device keeps for it.
fn refused_for(inner: &mut Inner, id: [u8; 16], code: &str) -> Error {
    match code {
        "unknown_request" => ended(inner, id),
        code => refused(code),
    }
}

/// The error of a relay's refusal that no call names on its own: the
/// request is no longer open for `unknown_request`, else the relay refused
/// it, by its code.
fn refused(code: &str) -> Error {
    match code {
        "unknown_request" => Closed::Lapsed.error(),
        "unknown_mailbox" => Error::new(
            ErrorCode::UnknownMailbox,
            crate::texts::error::UNKNOWN_MAILBOX,
        ),
        code => Error::new(
            ErrorCode::NotAllowed,
            crate::texts::error::pairing_refused(crate::sync::mapped_code(code)),
        ),
    }
}

/// Runs the future `make` gives on its own, beside the bridge, which
/// answers its calls one at a time: in the browser on the page's event
/// loop, natively on a thread of its own with a tokio runtime of its own,
/// as syncing runs. The future is made where it runs, so it need not be
/// `Send`. Returns whether it could start.
#[cfg(any(test, feature = "bridge"))]
pub(crate) fn spawn<F, Fut>(make: F) -> bool
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + 'static,
{
    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(make());
        true
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::Builder::new()
            .name("nocentraldb-pairing".into())
            .spawn(move || {
                if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    runtime.block_on(make());
                }
            })
            .is_ok()
    }
}

#[cfg(test)]
impl Inner {
    /// Shortens how long a request lives before the database asks after
    /// it.
    pub(crate) fn set_pairing_lifetime(&mut self, lifetime: Duration) {
        if let Some(sync) = self.sync.as_mut() {
            sync.mailbox.lifetime = lifetime;
        }
    }

    /// Records the database's own open request as answered, as when the
    /// answer came before it learned the positions.
    pub(crate) fn answer_own_pairing_request(&mut self) {
        if let Some(sync) = self.sync.as_mut()
            && let Some(outgoing) = &sync.mailbox.outgoing
        {
            outgoing
                .outcome
                .send_replace(Some(Outcome::Answered(Vec::new())));
        }
    }
}
