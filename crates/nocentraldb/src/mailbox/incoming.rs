//! The account device's side of a request without a scan (RFC 0019, "A
//! request without a scan", steps 4 to 7; "The challenge"; "In the SDK"):
//! it follows the mailbox while the app follows the requests, shows each
//! one with its kind and the requesting member's id and no fingerprint,
//! draws two positions and sends them through the relay, and pairs the new
//! device only when the two words the person typed from its screen match,
//! with at most three pairs of words. It keeps the invitation it held at
//! the challenge, and the positions, in the member's SQLite file until the
//! request closes.

use std::pin::Pin;
use std::task::{Context, Poll};

use futures_core::Stream;
use ncdb_core::mailbox as core;
use ncdb_core::view::PairingChallengeRecord;
use zeroize::Zeroizing;

use super::{Message, Received, ask, decline_unseen, ended, forget_challenge, refused_for, state};
use crate::date::Timestamp;
use crate::db::{Db, Inner, lock};
use crate::error::{Error, ErrorCode, storage};
use crate::handle::Shared;
use crate::id::SpaceId;
use crate::keys;
use crate::members::{Invitation, Notice, Role};
use crate::pairing::{Account, PairKind};
use crate::sync::wire::Answer;

/// The pairing requests that wait in the account's mailbox, from
/// [`Account::pairing_requests`]: a handle, as [`crate::SyncReport`] is.
#[derive(Debug)]
pub struct PairingRequests<'a> {
    db: &'a Db,
}

/// What [`IncomingPairing::accept`] returns: one notice per space the new
/// device was added to, and the spaces whose admins the app asks, as
/// [`Account::pair`] gives them. The answer went to the new device through
/// the relay.
#[derive(Clone, Debug)]
pub struct PairedThroughRelay {
    /// The spaces the new device was added to, each with its notice.
    pub added: Vec<(SpaceId, Notice)>,
    /// The spaces whose admins the app asks to add the new device.
    pub ask_admins: Vec<SpaceId>,
}

/// How many pairs of typed words that do not match a request takes before
/// the device declines it (RFC 0019, "The challenge": three attempts).
const ATTEMPTS: u8 = 3;

/// One open pairing request, as a device of the account shows it: the kind
/// and the member id the new device's invitation gives, and neither its
/// fingerprint nor its words, so that the person can only type what the
/// new device shows.
pub struct IncomingPairing {
    db: Shared,
    received: Received,
}

impl std::fmt::Debug for IncomingPairing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IncomingPairing")
            .field("kind", &self.received.kind)
            .field("member_id", &self.member_id())
            .finish_non_exhaustive()
    }
}

impl Account<'_> {
    /// The pairing requests in the account's mailbox (RFC 0019, "In the
    /// SDK"), on a device of the account. The device follows the mailbox
    /// while the app follows [`PairingRequests::subscribe`]. A database that
    /// holds no account key, one waiting to be paired or an agent, is
    /// refused at once with `NotAllowed` (Carsten, 2026-12-01, NOC-744), and
    /// so is one that syncs with no relay.
    pub fn pairing_requests(&self) -> Result<PairingRequests<'_>, Error> {
        let mut inner = self.db.lock();
        state(&mut inner)?;
        let holds = matches!(inner.account, keys::Account::Holds { .. });
        if !holds || inner.kind != ncdb_core::membership::MemberKind::Device {
            return Err(Error::new(
                ErrorCode::NotAllowed,
                crate::texts::error::PAIRING_REQUESTS_NEED_ACCOUNT_KEY,
            ));
        }
        Ok(PairingRequests { db: self.db })
    }
}

/// The requests the database holds now.
pub(crate) fn listed(inner: &Shared, received: Vec<Received>) -> Vec<IncomingPairing> {
    received
        .into_iter()
        .map(|received| IncomingPairing {
            db: inner.clone(),
            received,
        })
        .collect()
}

/// The open requests the device received, oldest first.
pub(crate) fn open(inner: &Inner) -> Vec<Received> {
    let mut open: Vec<Received> = inner
        .sync
        .as_ref()
        .map(|sync| sync.mailbox.incoming.values().cloned().collect())
        .unwrap_or_default();
    open.sort_by_key(|received| (received.posted_at, received.id));
    open
}

impl PairingRequests<'_> {
    /// The open requests as the device last received them. A request
    /// another device of the account challenged leaves the list. Without a
    /// follower, the device does not follow the mailbox, and the list is
    /// empty.
    pub fn current(&self) -> Vec<IncomingPairing> {
        let received = open(&self.db.lock());
        listed(&self.db.inner, received)
    }

    /// Follows the requests: the stream yields the list at once, and again
    /// whenever a request arrives or closes. The device follows the
    /// mailbox while a stream is held, and stops when the last one is
    /// dropped.
    pub fn subscribe(&self) -> impl Stream<Item = Vec<IncomingPairing>> + Unpin + use<> {
        let inner = self.db.inner.clone();
        Followed {
            following: Following::new(&inner),
            stream: Box::new(crate::sync::follow(&inner, open)),
            inner,
        }
    }
}

/// Keeps the device following the mailbox while it is held: one follower
/// of the requests.
pub(crate) struct Following(Shared);

impl Following {
    /// One more follower of the requests of the database `inner`.
    pub(crate) fn new(inner: &Shared) -> Following {
        let mut locked = lock(inner);
        if let Some(sync) = locked.sync.as_mut() {
            sync.mailbox.followers += 1;
            sync.mailbox.wake.notify_one();
        }
        Following(inner.clone())
    }

    /// The database it follows the requests of.
    #[cfg(any(test, feature = "bridge"))]
    pub(crate) fn inner(&self) -> &Shared {
        &self.0
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        let mut inner = lock(&self.0);
        if let Some(sync) = inner.sync.as_mut() {
            sync.mailbox.followers = sync.mailbox.followers.saturating_sub(1);
            sync.mailbox.wake.notify_one();
        }
    }
}

/// A stream of the open requests that keeps the device following.
struct Followed {
    stream: Box<dyn Stream<Item = Vec<Received>> + Unpin + Send>,
    inner: Shared,
    #[allow(dead_code)]
    following: Following,
}

impl Stream for Followed {
    type Item = Vec<IncomingPairing>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        match Pin::new(&mut self.stream).poll_next(cx) {
            Poll::Ready(Some(received)) => Poll::Ready(Some(listed(&self.inner, received))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

/// Two different positions from 1 to 32, in order, picked uniformly from
/// the platform's secure random generator, as the recovery code's are.
///
/// # Panics
///
/// When the platform has no secure generator.
fn pick() -> [usize; 2] {
    let mut picked = Vec::with_capacity(2);
    while picked.len() < 2 {
        let mut byte = [0u8; 1];
        getrandom::fill(&mut byte).expect("the platform's secure random generator failed");
        // The low five bits: every position is as likely.
        let position = usize::from(byte[0] & 0x1f) + 1;
        if !picked.contains(&position) {
            picked.push(position);
        }
    }
    picked.sort_unstable();
    [picked[0], picked[1]]
}

impl IncomingPairing {
    /// The open request `id` the device received, as the bridge names it;
    /// `None` once it closed.
    #[cfg(any(test, feature = "bridge"))]
    pub(crate) fn find(inner: &Shared, id: [u8; 16]) -> Option<IncomingPairing> {
        let received = open(&lock(inner)).into_iter().find(|r| r.id == id)?;
        Some(IncomingPairing {
            db: inner.clone(),
            received,
        })
    }

    /// The sealed request, as the relay sent it: the tests keep a record of
    /// it.
    #[cfg(test)]
    pub(crate) fn sealed(&self) -> &[u8] {
        &self.received.sealed
    }

    /// What the device received of the request: the tests list it again.
    #[cfg(test)]
    pub(crate) fn received(&self) -> &Received {
        &self.received
    }

    /// The request id the relay gave the request.
    #[cfg(any(test, feature = "bridge"))]
    pub(crate) fn id(&self) -> [u8; 16] {
        self.received.id
    }

    /// Whether a person's device or an agent asks.
    pub fn kind(&self) -> PairKind {
        self.received.kind
    }

    /// The id of the member that asks: the member the relay named as the
    /// request's sender. The device listed the request only after checking
    /// that its invitation derives the same id. It is the id
    /// [`Members::list`](crate::Members::list) shows once the member is
    /// added, and what [`Db::member`] gives on the new member's own
    /// database, so the app can name the member before and after the
    /// person accepts (NOC-983).
    pub fn member_id(&self) -> crate::MemberId {
        self.received.invitation.member()
    }

    /// When the relay accepted the request, by its clock.
    pub fn posted_at(&self) -> Timestamp {
        super::pending::timestamp(self.received.posted_at)
    }

    /// When the request lapses, by the relay's clock.
    pub fn until(&self) -> Timestamp {
        super::pending::timestamp(self.received.until)
    }

    /// Draws two different positions of the new device's 32 fingerprint
    /// words, from 1 to 32, sends them to the relay for this request, and
    /// gives them, in increasing order, once the relay took them (RFC 0019,
    /// "The challenge"). It keeps the invitation the device holds for this
    /// request, and the positions, in the member's SQLite file until the
    /// request closes: a later request with the same id and other sealed
    /// bytes is ignored, and [`IncomingPairing::accept`] checks against the
    /// invitation kept. The app need not show the positions: the new device
    /// shows the words in their order.
    ///
    /// A request that has positions already, another device's or this
    /// one's, is `NotAllowed`; one no longer open is `PairingExpired`.
    pub async fn challenge(&self) -> Result<[usize; 2], Error> {
        let positions = pick();
        let id = self.received.id;
        {
            let mut inner = lock(&self.db);
            let kept = inner.view.pairing_challenge(id).map_err(storage)?;
            if kept.is_some() {
                return Err(challenged_already());
            }
            if !state(&mut inner)?.incoming.contains_key(&id) {
                return Err(ended(&mut inner, id));
            }
            let record = PairingChallengeRecord {
                request: id,
                sealed: self.received.sealed.clone(),
                invitation: self.received.invitation.bytes(),
                posted_at: self.received.posted_at,
                until: self.received.until,
                positions: positions.map(|p| p as u8),
                wrong_answers: 0,
                answered_at: None,
            };
            if !inner
                .view
                .keep_pairing_challenge(&record)
                .map_err(storage)?
            {
                return Err(challenged_already());
            }
            state(&mut inner)?.challenging.insert(id);
        }
        let message = Message::Challenge {
            id,
            positions: positions.map(|p| p as u8),
        };
        let answer = ask(&self.db, message).await;
        let code = match answer {
            Ok(Answer::Error { code, .. }) => code,
            Ok(_) => {
                let mut inner = lock(&self.db);
                let mailbox = state(&mut inner)?;
                mailbox.challenging.remove(&id);
                mailbox.taken.insert(id);
                return Ok(positions);
            }
            Err(error) => {
                forget_challenge(&mut lock(&self.db), id);
                return Err(error);
            }
        };
        let mut inner = lock(&self.db);
        forget_challenge(&mut inner, id);
        if code == "not_allowed" {
            // The relay holds positions for the request that this device
            // has no record of: its own from before a record it lost, which
            // it declines; another device's challenge closes the request
            // here too, and the relay refuses this decline.
            decline_unseen(&mut inner, id);
            return Err(challenged_already());
        }
        Err(refused_for(&mut inner, id, &code))
    }

    /// Pairs the new device, with the two words the person typed from its
    /// screen, in the order it shows them. Letter case and the spacing
    /// around a word do not matter.
    ///
    /// Before the relay took this device's challenge, from its answer to
    /// [`IncomingPairing::challenge`] or, after a restart, from the replay
    /// of the challenged request, it is `NotAllowed`. When what the device
    /// kept of the challenge cannot be read, it declines the request and
    /// fails with `PairingDeclined`.
    ///
    /// When both words match the new device's fingerprint words at the
    /// positions this device drew, the SDK sends the answer through the
    /// relay, sealed to the new device's agreement key, adds the new device
    /// to its spaces as [`Account::pair`](crate::Account::pair) does once
    /// the relay took the answer, and returns the spaces it added it to.
    /// When the relay refuses the answer, it declines the request, adds
    /// nothing and fails with `PairingDeclined`. An add that fails is tried
    /// again inside the call; one that still fails makes the call fail, and
    /// the SDK tries the add again by itself, without the app, on the next
    /// open of the database and the next connection to the relay, until it
    /// succeeds.
    ///
    /// A word that does not match fails with `InvalidValue`, naming which of
    /// the two it is, first or second, never a word, with
    /// [`Error::position`] and [`Error::tries_left`] set, and the request stays
    /// open for a corrected answer, up to three pairs of words: the third
    /// pair that does not match declines the request and fails with
    /// `PairingDeclined`. A request no longer open is `PairingExpired`.
    pub async fn accept(&self, answers: [&str; 2]) -> Result<PairedThroughRelay, Error> {
        self.accept_with(answers, &[]).await
    }

    /// Pairs the agent of this request, as [`IncomingPairing::accept`]
    /// does, and adds it to each of `spaces` with its role once the relay
    /// took the answer, as [`Account::pair_agent`] takes them (RFC 0019,
    /// "In the SDK"; Carsten, 2026-12-13, NOC-929); `added` holds one
    /// `AgentAdded` notice per space it added. The spaces are checked as
    /// `pair_agent` checks them, once the words matched and before the
    /// answer is sent: a space where this device is no admin fails with
    /// `NotAllowed`, and a space it does not hold, the account space, or a
    /// space named twice with `InvalidValue`; the request stays open, and
    /// nothing is added or answered. A request of a device with spaces
    /// fails with `InvalidValue` the same way. The device keeps the spaces
    /// with the add it owes, so that an add that still fails is tried again,
    /// with the same spaces and roles, on the next open of the database and
    /// the next connection to the relay.
    pub async fn accept_agent(
        &self,
        answers: [&str; 2],
        spaces: &[(SpaceId, Role)],
    ) -> Result<PairedThroughRelay, Error> {
        self.accept_with(answers, spaces).await
    }

    /// [`IncomingPairing::accept`] with the spaces chosen for an agent.
    pub(crate) async fn accept_with(
        &self,
        answers: [&str; 2],
        spaces: &[(SpaceId, Role)],
    ) -> Result<PairedThroughRelay, Error> {
        let id = self.received.id;
        // Closing the request forgets its challenge: a closed request is
        // `PairingExpired` before it could look unchallenged.
        self.still_open()?;
        let kept = {
            let mut inner = lock(&self.db);
            let kept = inner.view.pairing_challenge(id);
            let taken = state(&mut inner)?.taken.contains(&id);
            match kept {
                Ok(None) => return Err(not_challenged()),
                // The relay has not taken this device's challenge yet.
                Ok(Some(_)) if !taken => return Err(not_challenged()),
                Ok(Some(kept)) => Invitation::read(&kept.invitation)
                    .ok()
                    .map(|invitation| (kept, invitation)),
                Err(_) => None,
            }
        };
        let Some((kept, invitation)) = kept else {
            // What it kept cannot be read, positions outside the list
            // included: it declines.
            forget_challenge(&mut lock(&self.db), id);
            self.answer(None).await?;
            return Err(not_restored());
        };
        let words = invitation.fingerprint().words();
        let wrong = kept
            .positions
            .iter()
            .zip(answers)
            .position(|(position, answer)| {
                let typed = Zeroizing::new(answer.trim().to_lowercase());
                words[usize::from(*position) - 1].to_lowercase() != *typed
            });
        if let Some(which) = wrong {
            let count = lock(&self.db)
                .view
                .count_wrong_pairing_answer(id)
                .map_err(storage)?
                .unwrap_or(ATTEMPTS);
            if count >= ATTEMPTS {
                forget_challenge(&mut lock(&self.db), id);
                self.answer(None).await?;
                return Err(declined_after_tries());
            }
            let name = if which == 0 { "first" } else { "second" };
            let position = if which == 0 { 1 } else { 2 };
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::pairing_word_wrong(name),
            )
            .with_wrong_word(position, ATTEMPTS - count));
        }
        // The answer goes out first, and the new device is added only once
        // the relay took it, as the one-scan way does (Carsten, 2026-12-19,
        // NOC-1005 D; NOC-927).
        let db = Db {
            inner: self.db.clone(),
        };
        let account = db.account();
        let prepared = account.prepare(self.received.kind, &invitation, spaces)?;
        let identity = {
            let inner = lock(&self.db);
            match &inner.account {
                keys::Account::Holds { statement, .. } => statement.recovery_key,
                _ => {
                    return Err(Error::new(
                        ErrorCode::NotAllowed,
                        crate::texts::error::PAIR_NEEDS_ACCOUNT_KEY,
                    ));
                }
            }
        };
        let sealed = core::seal_answer(&invitation.key, &identity, &prepared.answer.0.to_bytes())
            .map_err(|_| {
            Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::ACCOUNT_KEY_NOT_SEALABLE,
            )
        })?;
        // Before the answer goes out, the device keeps the add it will owe
        // the new member, so that a failed add or a restart after the relay
        // took the answer is tried again (pm, 2026-12-19, NOC-935).
        let marked = {
            let mut inner = lock(&self.db);
            let chosen: Vec<_> = spaces
                .iter()
                .map(|(space, role)| (space.0.0, (*role).into()))
                .collect();
            inner
                .view
                .keep_pairing_spaces(id, &chosen)
                .map_err(storage)?;
            inner
                .view
                .mark_pairing_answered(id, crate::clock::now_millis())
                .map_err(storage)?
        };
        if !marked {
            return Err(ended(&mut lock(&self.db), id));
        }
        // A lost connection leaves the mark: whether the relay took the
        // answer is not known, and the words matched.
        let refusal = self.send_answer(Some(sealed.to_vec())).await?;
        match refusal.as_deref() {
            None => {}
            // Not this device's challenge, or none: it declines and adds
            // nothing. The relay takes the decline only when no other
            // device challenged the request.
            Some("not_allowed") => {
                forget_challenge(&mut lock(&self.db), id);
                let _ = self.send_answer(None).await;
                return Err(Error::new(
                    ErrorCode::PairingDeclined,
                    crate::texts::error::PAIRING_ANSWER_REFUSED,
                ));
            }
            Some(code) => {
                forget_challenge(&mut lock(&self.db), id);
                return Err(refused_for(&mut lock(&self.db), id, code));
            }
        }
        // The add stays owed until it succeeds: an add that still fails
        // here is tried again on the next open and the next connection.
        let committed = account.commit(prepared).await;
        let mut inner = lock(&self.db);
        match committed {
            Ok((added, ask_admins)) => {
                forget_challenge(&mut inner, id);
                Ok(PairedThroughRelay { added, ask_admins })
            }
            Err(error) => {
                if let Some(sync) = inner.sync.as_mut() {
                    sync.mailbox.challenging.remove(&id);
                    sync.mailbox.taken.remove(&id);
                }
                Err(error)
            }
        }
    }

    /// Declines the request: the relay tells the new device, and the
    /// account's other devices stop showing it. A follower may decline a
    /// request nobody challenged; once one is challenged, only the device
    /// that challenged it declines it. A request no longer open is
    /// `PairingExpired`.
    pub async fn decline(&self) -> Result<(), Error> {
        self.still_open()?;
        self.answer(None).await?;
        forget_challenge(&mut lock(&self.db), self.received.id);
        Ok(())
    }

    /// `PairingExpired` once the request is no longer in the list: it
    /// closed, or this device no longer follows the mailbox.
    fn still_open(&self) -> Result<(), Error> {
        let mut inner = lock(&self.db);
        let open = state(&mut inner)?.incoming.contains_key(&self.received.id);
        match open {
            true => Ok(()),
            false => Err(ended(&mut inner, self.received.id)),
        }
    }

    /// Sends the sealed answer, or the decline, and closes the request here.
    async fn answer(&self, sealed: Option<Vec<u8>>) -> Result<(), Error> {
        match self.send_answer(sealed).await? {
            Some(code) => Err(refused_for(&mut lock(&self.db), self.received.id, &code)),
            None => Ok(()),
        }
    }

    /// Sends the sealed answer, or the decline, and closes the request here;
    /// the relay's refusal code, if it refused.
    async fn send_answer(&self, sealed: Option<Vec<u8>>) -> Result<Option<String>, Error> {
        let id = self.received.id;
        let answer = ask(&self.db, Message::Answer { id, sealed }).await?;
        let mut inner = lock(&self.db);
        if let Some(sync) = inner.sync.as_mut()
            && sync.mailbox.incoming.remove(&id).is_some()
        {
            // The relay took this device's answer or decline: a later call
            // finds the request answered.
            if !matches!(answer, Answer::Error { .. }) {
                sync.mailbox.closed.keep(id, "answered");
            }
            inner.status.notify();
        }
        Ok(match answer {
            Answer::Error { code, .. } => Some(code),
            _ => None,
        })
    }
}

fn challenged_already() -> Error {
    Error::new(
        ErrorCode::NotAllowed,
        crate::texts::error::PAIRING_CHALLENGED_ALREADY,
    )
}

fn not_challenged() -> Error {
    Error::new(
        ErrorCode::NotAllowed,
        crate::texts::error::PAIRING_NOT_CHALLENGED,
    )
}

fn not_restored() -> Error {
    Error::new(
        ErrorCode::PairingDeclined,
        crate::texts::error::PAIRING_CHALLENGE_NOT_RESTORED,
    )
}

fn declined_after_tries() -> Error {
    Error::new(
        ErrorCode::PairingDeclined,
        crate::texts::error::PAIRING_DECLINED_AFTER_THREE_TRIES,
    )
}
