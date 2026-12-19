//! The account device's side of a request without a scan (RFC 0019, "A
//! request without a scan", steps 4 to 6; "In the SDK"): it follows the
//! mailbox while the app follows the requests, shows each one with its
//! kind, fingerprint and the requesting member's id, asks the person for
//! two of the new device's fingerprint words, and pairs the new device only
//! when both match.

use std::pin::Pin;
use std::task::{Context, Poll};

use futures_core::Stream;
use ncdb_core::mailbox as core;
use zeroize::Zeroizing;

use super::{Message, Received, ask, refused, state};
use crate::date::Timestamp;
use crate::db::{Db, Inner, lock};
use crate::error::{Error, ErrorCode};
use crate::handle::Shared;
use crate::id::SpaceId;
use crate::keys;
use crate::members::{Fingerprint, Notice};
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

/// One open pairing request, as a device of the account shows it: the kind,
/// the fingerprint and the member id the new device's invitation gives. The
/// SDK picked the two positions of [`IncomingPairing::challenge`] when it
/// handed out this object.
pub struct IncomingPairing {
    db: Shared,
    received: Received,
    challenge: [usize; 2],
}

impl std::fmt::Debug for IncomingPairing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IncomingPairing")
            .field("kind", &self.received.kind)
            .field("member_id", &self.member_id())
            .field("fingerprint", &self.fingerprint())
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

/// The requests the database holds now, each with new positions to ask.
pub(crate) fn listed(inner: &Shared, received: Vec<Received>) -> Vec<IncomingPairing> {
    received
        .into_iter()
        .map(|received| IncomingPairing {
            db: inner.clone(),
            received,
            challenge: pick(),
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
    /// The open requests as the device last received them, each with two
    /// positions picked anew. Without a follower, the device does not
    /// follow the mailbox, and the list is empty.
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
    /// The open request `id` the device received, asked at the positions
    /// `challenge`, as the bridge holds them; `None` once it closed.
    #[cfg(any(test, feature = "bridge"))]
    pub(crate) fn find(
        inner: &Shared,
        id: [u8; 16],
        challenge: [usize; 2],
    ) -> Option<IncomingPairing> {
        let received = open(&lock(inner)).into_iter().find(|r| r.id == id)?;
        Some(IncomingPairing {
            db: inner.clone(),
            received,
            challenge,
        })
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

    /// The fingerprint the new device's invitation gives, as 60 digits: the
    /// new member's own, or for a device that links its own account, its
    /// old account's. The person compares it with the new device's screen.
    pub fn fingerprint(&self) -> Fingerprint {
        self.received.invitation.fingerprint()
    }

    /// The same fingerprint as its 32 words.
    pub fn fingerprint_words(&self) -> [&'static str; 32] {
        self.fingerprint().words()
    }

    /// When the relay accepted the request, by its clock.
    pub fn posted_at(&self) -> Timestamp {
        super::pending::timestamp(self.received.posted_at)
    }

    /// When the request lapses, by the relay's clock.
    pub fn until(&self) -> Timestamp {
        super::pending::timestamp(self.received.until)
    }

    /// The two positions of the fingerprint words, counted from 1 and in
    /// order, whose words the person types from the new device's screen
    /// into [`IncomingPairing::accept`]. They stay the same for this
    /// object; the next list picks new ones.
    pub fn challenge(&self) -> [usize; 2] {
        self.challenge
    }

    /// Pairs the new device, with the words the person typed from its
    /// screen at the positions of [`IncomingPairing::challenge`], in that
    /// order. Letter case and the spacing around a word do not matter. When
    /// both match, the SDK pairs the new device as [`Account::pair`] does,
    /// sends it the answer through the relay, sealed to its agreement key,
    /// and returns the spaces it added it to. A word that does not match
    /// fails with `InvalidValue`, naming its position, never a word, and the
    /// request stays open. A request no longer open is `PairingExpired`.
    pub async fn accept(&self, answers: [&str; 2]) -> Result<PairedThroughRelay, Error> {
        let [first, second] = self.challenge;
        self.accept_at([(first, answers[0]), (second, answers[1])])
            .await
    }

    /// [`IncomingPairing::accept`] with the positions given beside the
    /// words, as the bridge receives them; each position counts from 1.
    pub(crate) async fn accept_at(
        &self,
        answers: [(usize, &str); 2],
    ) -> Result<PairedThroughRelay, Error> {
        let words = self.fingerprint_words();
        for (position, answer) in answers {
            let typed = Zeroizing::new(answer.trim().to_lowercase());
            let expected = position
                .checked_sub(1)
                .and_then(|i| words.get(i))
                .map(|word| word.to_lowercase());
            if expected.as_deref() != Some(typed.as_str()) {
                return Err(Error::new(
                    ErrorCode::InvalidValue,
                    crate::texts::error::fingerprint_word_wrong(position),
                ));
            }
        }
        self.still_open()?;
        let mut positions = answers.map(|(position, _)| position as u8);
        positions.sort_unstable();
        self.challenge_relay(positions).await?;
        let db = Db {
            inner: self.db.clone(),
        };
        let invitation = &self.received.invitation;
        let paired = db.account().pair(self.received.kind, invitation).await?;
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
        let sealed = core::seal_answer(&invitation.key, &identity, &paired.answer.0.to_bytes())
            .map_err(|_| {
                Error::new(
                    ErrorCode::InvalidValue,
                    crate::texts::error::ACCOUNT_KEY_NOT_SEALABLE,
                )
            })?;
        self.answer(Some(sealed.to_vec())).await?;
        Ok(PairedThroughRelay {
            added: paired.added,
            ask_admins: paired.ask_admins,
        })
    }

    /// Declines the request: the relay tells the new device, and the
    /// account's other devices stop showing it. A request no longer open is
    /// `PairingExpired`.
    pub async fn decline(&self) -> Result<(), Error> {
        self.still_open()?;
        self.answer(None).await
    }

    /// `PairingExpired` once the request is no longer in the list: it
    /// closed, or this device no longer follows the mailbox.
    fn still_open(&self) -> Result<(), Error> {
        let mut inner = lock(&self.db);
        let open = state(&mut inner)?.incoming.contains_key(&self.received.id);
        match open {
            true => Ok(()),
            false => Err(Error::new(
                ErrorCode::PairingExpired,
                crate::texts::error::PAIRING_EXPIRED,
            )),
        }
    }

    /// Sends the two positions to the relay, which takes a request's answer
    /// only once a device of the account challenged it (RFC 0019, "The
    /// challenge"). Until `challenge()` sends them itself (NOC-935), the
    /// SDK sends them once the typed words matched, right before it pairs.
    async fn challenge_relay(&self, positions: [u8; 2]) -> Result<(), Error> {
        let id = self.received.id;
        match ask(&self.db, Message::Challenge { id, positions }).await? {
            Answer::Error { code, .. } => Err(refused(&code)),
            _ => Ok(()),
        }
    }

    /// Sends the sealed answer, or the decline, and closes the request here.
    async fn answer(&self, sealed: Option<Vec<u8>>) -> Result<(), Error> {
        let id = self.received.id;
        let answer = ask(&self.db, Message::Answer { id, sealed }).await?;
        let mut inner = lock(&self.db);
        if let Some(sync) = inner.sync.as_mut()
            && sync.mailbox.incoming.remove(&id).is_some()
        {
            inner.status.notify();
        }
        match answer {
            Answer::Error { code, .. } => Err(refused(&code)),
            _ => Ok(()),
        }
    }
}
