//! What the new device's two ways share (RFC 0019, "A request without a
//! scan" and "One scan, the answer through the mailbox"): a request or a
//! wait it holds open at the relay, one at a time, which a device of the
//! account answers with a sealed answer that the new device opens, checks
//! against the identity it asked, and completes the pairing with.

use ncdb_core::mailbox as core;
use ncdb_core::membership::MemberKind;
use ncdb_core::pairing::PairingAnswer as CoreAnswer;
use tokio::sync::watch;

use super::{Closed, Message, Outcome, Outgoing, ask, record, refused, settle, state};
use crate::date::Timestamp;
use crate::db::{Db, Inner, lock};
use crate::error::{Error, ErrorCode};
use crate::handle::Shared;
use crate::keys;
use crate::members::Notice;
use crate::pairing::PairingAnswer;
use crate::sync::time::{self, Instant};
use crate::sync::wire::Answer;

/// How long after a `pairing-status` that found the request still open
/// the new device asks again: the relay's clock decides when it lapsed.
const ASK_AGAIN: std::time::Duration = std::time::Duration::from_secs(1);

/// A request or a wait this database holds open at the relay.
pub(super) struct Pending {
    db: Shared,
    identity: [u8; 32],
    id: [u8; 16],
    outcome: watch::Receiver<Option<Outcome>>,
    challenge: watch::Receiver<Option<[u8; 2]>>,
}

/// The 32 bytes of an identity given as 64 hexadecimal digits, in either
/// case.
pub(crate) fn identity_of(text: &str) -> Result<[u8; 32], Error> {
    let not_hex = || {
        Error::new(
            ErrorCode::InvalidValue,
            crate::texts::error::IDENTITY_NOT_HEX,
        )
    };
    if text.len() != 64 || !text.is_ascii() {
        return Err(not_hex());
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).map_err(|_| not_hex())?;
    }
    Ok(out)
}

/// A time of the relay, in milliseconds since the Unix epoch.
pub(super) fn timestamp(millis: u64) -> Timestamp {
    i64::try_from(millis)
        .ok()
        .and_then(|millis| Timestamp::from_millis(millis).ok())
        .unwrap_or_else(|| Timestamp::from_millis(0).expect("the epoch is a timestamp"))
}

/// Checks that this database may ask the account `identity` to pair it,
/// before anything reaches the relay: it waits to be paired, or is a device
/// with an account of its own, which the pairing links; one already of
/// that account, an agent that holds a certificate and a sub-agent may
/// not. One request or wait at a time (Carsten, 2026-12-01, NOC-744).
pub(super) fn may_ask(inner: &mut Inner, identity: &[u8; 32]) -> Result<(), Error> {
    let not_waiting = || {
        Error::new(
            ErrorCode::NotAllowed,
            crate::texts::error::NOT_WAITING_TO_BE_PAIRED,
        )
    };
    state(inner)?;
    match &inner.account {
        _ if inner.kind == MemberKind::SubAgent => {
            return Err(Error::new(
                ErrorCode::NotAllowed,
                crate::texts::error::SUB_AGENT_NOT_PAIRED,
            ));
        }
        keys::Account::None => {}
        keys::Account::Holds { statement, .. }
            if inner.kind == MemberKind::Device && statement.recovery_key != *identity => {}
        _ => return Err(not_waiting()),
    }
    let open = state(inner)?
        .outgoing
        .as_ref()
        .is_some_and(|outgoing| outgoing.outcome.borrow().is_none());
    if open {
        return Err(Error::new(
            ErrorCode::NotAllowed,
            crate::texts::error::PAIRING_REQUEST_OPEN,
        ));
    }
    Ok(())
}

impl Pending {
    /// Sends `message`, a request or a wait for the account `identity`, and
    /// holds it open with the request id and the until the relay gave it.
    pub(super) async fn post(
        db: &Shared,
        identity: [u8; 32],
        message: Message,
    ) -> Result<(Pending, Timestamp), Error> {
        let (id, until) = match ask(db, message).await? {
            Answer::PairingPosted { id, until, .. } => (id, until),
            Answer::Error {
                code, retry_after, ..
            } if code == "rate_limited" => {
                let text = match retry_after {
                    Some(_) => crate::texts::error::MAILBOX_FULL,
                    None => crate::texts::error::PAIRING_REQUEST_OPEN,
                };
                return Err(Error::new(ErrorCode::NotAllowed, text));
            }
            Answer::Error { code, .. } => return Err(refused(&code)),
            _ => return Err(refused(super::MALFORMED)),
        };
        let (outcome, receiver) = watch::channel(None);
        let (challenge, challenged) = watch::channel(None);
        let mut inner = lock(db);
        let state = state(&mut inner)?;
        state.outgoing = Some(Outgoing {
            id,
            deadline: Instant::now() + state.lifetime,
            outcome,
            challenge,
        });
        let pending = Pending {
            db: db.clone(),
            identity,
            id,
            outcome: receiver,
            challenge: challenged,
        };
        Ok((pending, timestamp(until)))
    }

    /// Waits until a device of the account answered, then completes the
    /// pairing as [`crate::pairing::Account::complete_pairing`] does and
    /// gives its notices.
    pub(super) async fn completed(&self) -> Result<Vec<Notice>, Error> {
        let outcome = self.ended().await?;
        self.finish(outcome).await
    }

    /// [`Pending::completed`], which gives up with `None` when `stop`
    /// resolves while the request is still open. Once the request closed,
    /// with an answer above all, it finishes whatever `stop` does: the
    /// pairing it completes is not cut in half (NOC-1060).
    // Only the bridge ends a wait at a close (NOC-1060).
    #[cfg(any(test, feature = "bridge"))]
    pub(super) async fn completed_unless(
        &self,
        stop: impl Future<Output = ()>,
    ) -> Option<Result<Vec<Notice>, Error>> {
        let outcome = tokio::select! {
            outcome = self.ended() => outcome,
            () = stop => return None,
        };
        Some(match outcome {
            Ok(outcome) => self.finish(outcome).await,
            Err(error) => Err(error),
        })
    }

    /// Waits until the request closed, and gives how.
    async fn ended(&self) -> Result<Outcome, Error> {
        let mut outcome = self.outcome.clone();
        loop {
            if let Some(outcome) = outcome.borrow_and_update().clone() {
                return Ok(outcome);
            }
            let deadline = self.deadline();
            tokio::select! {
                changed = outcome.changed() => if changed.is_err() {
                    return Ok(Outcome::Lapsed);
                },
                () = time::sleep_until(deadline) => self.ask_after().await?,
            }
        }
    }

    /// Completes the pairing with the answer of a request that closed with
    /// one; any other end fails.
    async fn finish(&self, outcome: Outcome) -> Result<Vec<Notice>, Error> {
        match outcome {
            Outcome::Answered(sealed) => self.complete(&sealed).await,
            Outcome::Declined => Err(Error::new(
                ErrorCode::PairingDeclined,
                crate::texts::error::PAIRING_DECLINED,
            )),
            Outcome::Lapsed => Err(Closed::Lapsed.error()),
            Outcome::Withdrawn => Err(Closed::Withdrawn.error()),
        }
    }

    /// Waits until a device of the account challenged the request, and
    /// gives the two positions it drew. A request that closes unchallenged
    /// fails as [`Pending::completed`] does: `PairingDeclined` when
    /// declined, `PairingExpired` when it lapsed or was withdrawn, and
    /// `PairingExpired` with the reason "answered" when it was answered
    /// before this device learned the positions.
    pub(super) async fn challenged(&self) -> Result<[u8; 2], Error> {
        let mut challenge = self.challenge.clone();
        let mut outcome = self.outcome.clone();
        loop {
            if let Some(positions) = *challenge.borrow_and_update() {
                return Ok(positions);
            }
            if let Some(outcome) = outcome.borrow_and_update().clone() {
                return Err(match outcome {
                    Outcome::Declined => Error::new(
                        ErrorCode::PairingDeclined,
                        crate::texts::error::PAIRING_DECLINED,
                    ),
                    Outcome::Answered(_) => Closed::Answered.error(),
                    Outcome::Lapsed => Closed::Lapsed.error(),
                    Outcome::Withdrawn => Closed::Withdrawn.error(),
                });
            }
            let deadline = self.deadline();
            tokio::select! {
                changed = challenge.changed() => if changed.is_err() {
                    return Err(Closed::Lapsed.error());
                },
                _ = outcome.changed() => {}
                () = time::sleep_until(deadline) => self.ask_after().await?,
            }
        }
    }

    /// Withdraws it at the relay; one no longer open is `PairingExpired`,
    /// with the reason of what this database knows became of it.
    pub(super) async fn withdraw(&self) -> Result<(), Error> {
        let answer = ask(&self.db, Message::Withdraw { id: self.id }).await?;
        record(&mut lock(&self.db), self.id, Outcome::Withdrawn);
        match answer {
            Answer::Error { code, .. } if code == "unknown_request" => {
                Err(match self.outcome.borrow().clone() {
                    Some(Outcome::Answered(_) | Outcome::Declined) => Closed::Answered.error(),
                    _ => Closed::Lapsed.error(),
                })
            }
            Answer::Error { code, .. } => Err(refused(&code)),
            _ => Ok(()),
        }
    }

    /// When the database asks the relay after it next.
    fn deadline(&self) -> Instant {
        let mut inner = lock(&self.db);
        match inner
            .sync
            .as_mut()
            .and_then(|s| s.mailbox.outgoing.as_ref())
        {
            Some(outgoing) if outgoing.id == self.id => outgoing.deadline,
            _ => Instant::now(),
        }
    }

    /// Asks the relay what became of it, once its time is over by this
    /// device's clock: one the relay still holds open is asked after again
    /// a second later.
    async fn ask_after(&self) -> Result<(), Error> {
        let answer = ask(&self.db, Message::Status { id: self.id }).await?;
        let mut inner = lock(&self.db);
        settle(&mut inner, self.id, &answer);
        if let Some(sync) = inner.sync.as_mut()
            && let Some(outgoing) = sync.mailbox.outgoing.as_mut()
            && outgoing.id == self.id
        {
            outgoing.deadline = Instant::now() + ASK_AGAIN;
        }
        Ok(())
    }

    /// Opens the sealed answer, checks that it is of the account this
    /// database asked, and completes the pairing.
    async fn complete(&self, sealed: &[u8]) -> Result<Vec<Notice>, Error> {
        let member = lock(&self.db).member.key();
        let answer = core::open_answer(&member, &self.identity, sealed)
            .ok()
            .and_then(|bytes| CoreAnswer::from_bytes(&bytes).ok())
            .ok_or_else(|| {
                Error::new(
                    ErrorCode::InvalidCertificate,
                    crate::texts::error::ANSWER_DOES_NOT_OPEN,
                )
            })?;
        if answer.recovery_key() != self.identity {
            return Err(Error::new(
                ErrorCode::InvalidCertificate,
                crate::texts::error::ANSWER_OF_ANOTHER_ACCOUNT,
            ));
        }
        let db = Db {
            inner: self.db.clone(),
        };
        let notices = db
            .account()
            .complete_pairing(&PairingAnswer(answer))
            .await?;
        if let Some(sync) = lock(&self.db).sync.as_mut() {
            sync.mailbox.outgoing = None;
        }
        Ok(notices)
    }
}
