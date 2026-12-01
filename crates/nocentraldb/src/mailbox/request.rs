//! The new device's side of a request without a scan (RFC 0019, "A request
//! without a scan", steps 1 to 3 and 7; "In the SDK"): it fetches and
//! checks the account's mailbox record, seals its invitation to the
//! mailbox key and posts it, shows its fingerprint, and completes the
//! pairing with the answer that comes back.

use std::sync::{Arc, Mutex};

use ncdb_core::mailbox::{self as core, MailboxRecord};
use ncdb_core::membership::MemberKind;
use ncdb_core::pairing::PairingAnswer as CoreAnswer;
use tokio::sync::watch;

use super::{Message, Outcome, Outgoing, ask, refused, settle, state};
use crate::date::Timestamp;
use crate::db::{Db, Inner, lock};
use crate::error::{Error, ErrorCode};
use crate::keys;
use crate::members::{Fingerprint, Invitation, Notice};
use crate::pairing::{Account, PairingAnswer};
use crate::sync::time::{self, Instant};
use crate::sync::wire::Answer;

/// How long after a `pairing-status` that found the request still open
/// the new device asks again: the relay's clock decides when it lapsed.
const ASK_AGAIN: std::time::Duration = std::time::Duration::from_secs(1);

/// A pairing request this database posted through the relay, from
/// [`Account::request_pairing`]. The app shows its fingerprint, as digits
/// and as words, for the person to type two of the words into a device of
/// the account and compare the rest.
pub struct PairingRequest {
    db: Arc<Mutex<Inner>>,
    identity: [u8; 32],
    id: [u8; 16],
    until: Timestamp,
    fingerprint: Fingerprint,
    outcome: watch::Receiver<Option<Outcome>>,
}

impl std::fmt::Debug for PairingRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingRequest")
            .field("fingerprint", &self.fingerprint)
            .field("until", &self.until)
            .finish_non_exhaustive()
    }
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

impl Account<'_> {
    /// Asks the account whose identity is `identity`, 64 hexadecimal
    /// digits, to pair this database, through the account's pairing mailbox
    /// at the relay (RFC 0019, "A request without a scan"). It fetches the
    /// account's mailbox record and checks it against the identity, seals
    /// this database's invitation to the mailbox key, and posts it.
    ///
    /// An identity that is not 64 hexadecimal digits is `InvalidValue`,
    /// before anything reaches the relay. A relay that holds no mailbox for
    /// the account is `UnknownMailbox`; a record that does not hold for the
    /// identity is `InvalidCertificate`, and nothing is sealed (NOC-744). A
    /// database opened without a relay, one that is already of the account,
    /// and an agent or a sub-agent that holds a certificate are
    /// `NotAllowed`, and so is a second request while this database's first
    /// one is open, before anything reaches the relay (NOC-744). While the
    /// relay cannot be reached, the call waits for it, with no time limit of
    /// its own; `withdraw` ends a posted request (NOC-744).
    pub async fn request_pairing(&self, identity: &str) -> Result<PairingRequest, Error> {
        let identity = identity_of(identity)?;
        let (invitation, lifetime) = {
            let mut inner = self.db.lock();
            may_request(&inner, &identity)?;
            let state = state(&mut inner)?;
            // One open request at a time, refused here before the relay
            // (Carsten, 2026-12-01, NOC-744).
            let open = state
                .outgoing
                .as_ref()
                .is_some_and(|outgoing| outgoing.outcome.borrow().is_none());
            if open {
                return Err(Error::new(
                    ErrorCode::NotAllowed,
                    crate::texts::error::PAIRING_REQUEST_OPEN,
                ));
            }
            let lifetime = state.lifetime;
            (Invitation::of(&inner), lifetime)
        };
        let db = &self.db.inner;
        let record = match ask(db, Message::Mailbox { identity }).await? {
            Answer::Mailbox { record, .. } => MailboxRecord::decode(&record)
                .ok()
                .filter(|record| record.verify(&identity))
                .ok_or_else(|| {
                    Error::new(
                        ErrorCode::InvalidCertificate,
                        crate::texts::error::MAILBOX_RECORD_DOES_NOT_HOLD,
                    )
                })?,
            Answer::Error { code, .. } => return Err(refused(&code)),
            _ => return Err(refused(super::MALFORMED)),
        };
        let sealed = core::seal_request(&record, &invitation.bytes()).map_err(|_| {
            Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::ACCOUNT_KEY_NOT_SEALABLE,
            )
        })?;
        let posted = ask(
            db,
            Message::RequestPairing {
                identity,
                sealed: sealed.to_vec(),
            },
        )
        .await?;
        let (id, until) = match posted {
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
        let mut inner = lock(db);
        state(&mut inner)?.outgoing = Some(Outgoing {
            id,
            deadline: Instant::now() + lifetime,
            outcome,
        });
        Ok(PairingRequest {
            db: db.clone(),
            identity,
            id,
            until: timestamp(until),
            fingerprint: invitation.fingerprint(),
            outcome: receiver,
        })
    }
}

/// Whether this database may ask the account `identity` to pair it: it
/// waits to be paired, or is a device with an account of its own, which
/// the pairing links; one already of that account, an agent that holds a
/// certificate and a sub-agent may not.
fn may_request(inner: &Inner, identity: &[u8; 32]) -> Result<(), Error> {
    let not_waiting = || {
        Error::new(
            ErrorCode::NotAllowed,
            crate::texts::error::NOT_WAITING_TO_BE_PAIRED,
        )
    };
    if inner.sync.is_none() {
        return Err(Error::new(
            ErrorCode::NotAllowed,
            crate::texts::error::PAIRING_NEEDS_RELAY,
        ));
    }
    match &inner.account {
        _ if inner.kind == MemberKind::SubAgent => Err(Error::new(
            ErrorCode::NotAllowed,
            crate::texts::error::SUB_AGENT_NOT_PAIRED,
        )),
        keys::Account::None => Ok(()),
        keys::Account::Holds { statement, .. }
            if inner.kind == MemberKind::Device && statement.recovery_key != *identity =>
        {
            Ok(())
        }
        _ => Err(not_waiting()),
    }
}

impl PairingRequest {
    /// The fingerprint of this database's invitation, as
    /// [`Invitation::fingerprint`] gives it: its member's own while it waits
    /// to be paired, its old account's when the pairing links an account.
    /// It shows as 60 digits.
    pub fn fingerprint(&self) -> Fingerprint {
        self.fingerprint.clone()
    }

    /// The same fingerprint as its 32 words, which the app shows in eight
    /// blocks of four, and two of which the person types into the device of
    /// the account.
    pub fn fingerprint_words(&self) -> [&'static str; 32] {
        self.fingerprint.words()
    }

    /// When the request lapses, by the relay's clock: 10 minutes after the
    /// relay accepted it.
    pub fn until(&self) -> Timestamp {
        self.until
    }

    /// Waits until a device of the account answered the request, then
    /// completes the pairing as [`Account::complete_pairing`] does and
    /// gives its notices. A declined request fails with `PairingDeclined`,
    /// one that lapsed or was withdrawn with `PairingExpired`. An answer
    /// that is not of the account this database asked, or does not open
    /// for it, is `InvalidCertificate` and changes nothing.
    pub async fn completed(&self) -> Result<Vec<Notice>, Error> {
        let mut outcome = self.outcome.clone();
        let outcome = loop {
            if let Some(outcome) = outcome.borrow_and_update().clone() {
                break outcome;
            }
            let deadline = self.deadline();
            tokio::select! {
                changed = outcome.changed() => if changed.is_err() {
                    break Outcome::Expired;
                },
                () = time::sleep_until(deadline) => self.ask_after().await?,
            }
        };
        match outcome {
            Outcome::Answered(sealed) => self.complete(&sealed).await,
            Outcome::Declined => Err(Error::new(
                ErrorCode::PairingDeclined,
                crate::texts::error::PAIRING_DECLINED,
            )),
            Outcome::Expired => Err(Error::new(
                ErrorCode::PairingExpired,
                crate::texts::error::PAIRING_EXPIRED,
            )),
        }
    }

    /// Withdraws the request: the relay deletes it, the devices of the
    /// account stop showing it, and [`PairingRequest::completed`] fails
    /// with `PairingExpired`. A request no longer open is `PairingExpired`.
    pub async fn withdraw(&self) -> Result<(), Error> {
        let answer = ask(&self.db, Message::Withdraw { id: self.id }).await?;
        settle(
            &mut lock(&self.db),
            self.id,
            &Answer::Error {
                req: None,
                code: "unknown_request".into(),
                retry_after: None,
                removal: None,
            },
        );
        match answer {
            Answer::Error { code, .. } => Err(refused(&code)),
            _ => Ok(()),
        }
    }

    /// When the database asks the relay after its request next.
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

    /// Asks the relay what became of the request, once its time is over by
    /// this device's clock: a request the relay still holds open is asked
    /// after again a second later.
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
