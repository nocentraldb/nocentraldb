//! An account's pairing mailbox at the relay (RFC 0019, "R1. A pairing
//! mailbox per account"): the checks of "Who reads and who posts", the
//! limits, the lifetime of "How long a request lives", and the requests of
//! "In the protocol". The relay reads no request and no answer: it checks
//! their lengths, stores them and hands them on.
//!
//! The connection keeps which mailbox it follows. Each call that only a
//! follower may make takes that identity as `following`, none when the
//! connection follows no mailbox, and refuses with `not_allowed` without
//! one.

use std::fmt;

use ncdb_core::ids::MemberId;
use ncdb_core::mailbox::{MailboxRecord, SEALED_ANSWER, SEALED_REQUEST};
use ncdb_core::membership::{Certificate, MemberKind};

use crate::error::ErrorCode;
use crate::relay::Relay;
use crate::store::StoreError;
use crate::store::pairing::{
    Challenge, Challenged, Close, Lapsed, NewPairing, Opened, Pairing, PairingState, PairingStore,
    Replaced, RequestId, StoredRecord,
};

/// How long a request or a wait lives at the relay from when it accepted
/// it, by its clock: 10 minutes, in milliseconds (RFC 0019, "How long a
/// request lives"; Carsten, 2026-11-28, NOC-599).
pub const PAIRING_LIFETIME: u64 = 10 * 60 * 1000;

/// A request or a wait the relay accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Posted {
    /// The id the relay gave it.
    pub id: RequestId,
    /// When the relay accepted it, in milliseconds since the Unix epoch.
    pub posted_at: u64,
    /// When it lapses, in milliseconds since the Unix epoch.
    pub until: u64,
    /// The member's open request or wait it took the place of, if any (RFC
    /// 0019, "What the relay checks"): for a request, its mailbox's
    /// followers learn that it closed with the reason `"replaced"`.
    pub replaced: Option<Replaced>,
}

/// A refusal of a request or a wait: its code, and for `rate_limited` of a
/// full mailbox, the whole seconds until its oldest open one lapses (RFC
/// 0007, "The errors", key 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairingError {
    /// The code.
    pub code: ErrorCode,
    /// The seconds after which a retry may find a free place.
    pub retry_after: Option<u64>,
}

impl From<StoreError> for PairingError {
    /// A backend that failed stored nothing.
    fn from(error: StoreError) -> PairingError {
        ErrorCode::from(error).into()
    }
}

impl From<ErrorCode> for PairingError {
    fn from(code: ErrorCode) -> PairingError {
        PairingError {
            code,
            retry_after: None,
        }
    }
}

/// What `pairing-status` finds of a request or a wait.
#[derive(Clone, PartialEq, Eq)]
pub enum Status {
    /// Still open, until this time.
    Open {
        /// When it lapses.
        until: u64,
        /// The positions of its challenge, once a device of the account
        /// challenged it.
        positions: Option<[u8; 2]>,
    },
    /// Answered with these sealed bytes, or declined: none.
    Answered(Option<Vec<u8>>),
}

impl fmt::Debug for Status {
    /// Never the sealed bytes: their length.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Status::Open { until, positions } => {
                write!(f, "Open {{ until: {until}, positions: {positions:?} }}")
            }
            Status::Answered(Some(sealed)) => write!(f, "Answered({} bytes)", sealed.len()),
            Status::Answered(None) => f.write_str("Declined"),
        }
    }
}

impl<S: PairingStore> Relay<S> {
    /// `mailbox`: the account's mailbox record, as its canonical bytes.
    /// `unknown_mailbox` when the relay does not serve the account or holds
    /// no record for it.
    pub async fn mailbox(&self, identity: [u8; 32]) -> Result<Vec<u8>, ErrorCode> {
        if !self.serves(identity).await? {
            return Err(ErrorCode::UnknownMailbox);
        }
        match self.store().mailbox_record(identity).await? {
            Some(record) => Ok(record.bytes),
            None => Err(ErrorCode::UnknownMailbox),
        }
    }

    /// `follow-mailbox`: checks, from public data only, that `member` may
    /// follow the mailbox of the account that certified it, keeps the record
    /// when it is newer than the stored one, and returns the account's
    /// identity, which the connection then follows.
    ///
    /// Bytes that are not a certificate's or a record's canonical map are
    /// `malformed`. The certificate must be the connection's member's, of a
    /// device, carry an account key statement and verify under the account
    /// key it names; the statement's number must be no lower than the
    /// highest the relay has seen for the identity; and the record must
    /// carry that statement and verify. Otherwise `not_allowed`. An account
    /// the relay does not serve is `unknown_mailbox`.
    pub async fn follow_mailbox(
        &self,
        member: MemberId,
        certificate: &[u8],
        record: &[u8],
    ) -> Result<[u8; 32], ErrorCode> {
        let certificate = Certificate::decode(certificate)
            .ok()
            .filter(|decoded| decoded.encode() == certificate)
            .ok_or(ErrorCode::Malformed)?;
        let parsed = MailboxRecord::decode(record)
            .ok()
            .filter(|decoded| decoded.encode() == record)
            .ok_or(ErrorCode::Malformed)?;
        let Some(statement) = certificate.statement.as_deref() else {
            return Err(ErrorCode::NotAllowed);
        };
        let identity = statement.recovery_key;
        let holds = certificate.member == member
            && certificate.kind == MemberKind::Device
            && certificate.verify(&statement.account_key)
            && parsed.statement == *statement
            && parsed.verify(&identity);
        if !holds {
            return Err(ErrorCode::NotAllowed);
        }
        // A lost device's statement, which a newer account key replaced.
        let highest = self.store().statement(identity).await?;
        if highest.is_some_and(|highest| highest > statement.number) {
            return Err(ErrorCode::NotAllowed);
        }
        if !self.serves(identity).await? {
            return Err(ErrorCode::UnknownMailbox);
        }
        let stored = StoredRecord {
            number: statement.number,
            bytes: record.to_vec(),
        };
        self.store().put_mailbox_record(identity, stored).await?;
        Ok(identity)
    }

    /// `request-pairing`: posts `member`'s sealed request to the account's
    /// mailbox. Sealed bytes of another length than 317 are `malformed`; an
    /// account the relay does not serve, or whose record it does not hold,
    /// is `unknown_mailbox`; the limits answer `rate_limited`. It takes the
    /// place of the member's open request or wait, whichever account that
    /// was for, and says which in [`Posted::replaced`].
    pub async fn request_pairing(
        &self,
        member: MemberId,
        identity: [u8; 32],
        sealed: Vec<u8>,
    ) -> Result<Posted, PairingError> {
        if sealed.len() != SEALED_REQUEST {
            return Err(ErrorCode::Malformed.into());
        }
        if !self.serves(identity).await? || self.store().mailbox_record(identity).await?.is_none() {
            return Err(ErrorCode::UnknownMailbox.into());
        }
        self.open(member, identity, Some(sealed)).await
    }

    /// `wait-pairing`: `member` waits for an answer from the account. It
    /// needs no record, since nothing is sealed to it; an account the relay
    /// does not serve is `unknown_mailbox`. It takes the place of the
    /// member's open request or wait, as `request-pairing` does.
    pub async fn wait_pairing(
        &self,
        member: MemberId,
        identity: [u8; 32],
    ) -> Result<Posted, PairingError> {
        if !self.serves(identity).await? {
            return Err(ErrorCode::UnknownMailbox.into());
        }
        self.open(member, identity, None).await
    }

    /// The open requests of the mailbox the connection follows, in the
    /// order they were posted, which a device receives when it starts to
    /// follow. Waits are never shown.
    pub async fn open_requests(
        &self,
        following: Option<[u8; 32]>,
    ) -> Result<Vec<Pairing>, ErrorCode> {
        let identity = following.ok_or(ErrorCode::NotAllowed)?;
        Ok(self.store().open_requests(identity, self.clock()).await?)
    }

    /// `answer-pairing`: `member` answers the request `id` of the mailbox
    /// the connection follows with sealed bytes, or declines it with none.
    /// It returns the member that posted it, to whose connections the
    /// answer goes. The first answer or decline closes a request; a later
    /// one, a lapsed or withdrawn request, or one of another mailbox is
    /// `unknown_request`. An answer needs a challenge, and a challenged
    /// request is answered or declined only by the member that challenged
    /// it; otherwise `not_allowed` (RFC 0019, "What the relay checks").
    pub async fn answer_pairing(
        &self,
        following: Option<[u8; 32]>,
        member: MemberId,
        id: RequestId,
        sealed: Option<Vec<u8>>,
    ) -> Result<MemberId, ErrorCode> {
        let identity = following.ok_or(ErrorCode::NotAllowed)?;
        if sealed.as_ref().is_some_and(|s| s.len() != SEALED_ANSWER) {
            return Err(ErrorCode::Malformed);
        }
        let now = self.clock();
        let pairing = self.open_request(identity, id, now).await?;
        let allowed = match (&pairing.challenge, &sealed) {
            (Some(challenge), _) => challenge.member == member,
            (None, answer) => answer.is_none(),
        };
        if !allowed {
            return Err(ErrorCode::NotAllowed);
        }
        let close = match sealed {
            Some(sealed) => Close::Answer(sealed),
            None => Close::Decline,
        };
        if self
            .store()
            .close_request(id, identity, member, close, now)
            .await?
        {
            return Ok(pairing.member);
        }
        // Another connection closed it or challenged it in between.
        match self.open_request(identity, id, now).await {
            Ok(_) => Err(ErrorCode::NotAllowed),
            Err(code) => Err(code),
        }
    }

    /// `challenge-pairing`: `member` challenges the open request `id` of the
    /// mailbox the connection follows with two positions, different, from 1
    /// to 32 and increasing, or `malformed`. It returns the member that
    /// posted it, to whose connections `pairing-challenge` goes. The first
    /// challenge is taken; a request that has one refuses another with
    /// `not_allowed`, its own member's included, and one that lapsed, was
    /// withdrawn, answered or declined, or is another mailbox's, is
    /// `unknown_request` (RFC 0019, "What the relay checks").
    pub async fn challenge_pairing(
        &self,
        following: Option<[u8; 32]>,
        member: MemberId,
        id: RequestId,
        positions: [u8; 2],
    ) -> Result<MemberId, ErrorCode> {
        let identity = following.ok_or(ErrorCode::NotAllowed)?;
        let [first, second] = positions;
        if first < 1 || second > 32 || first >= second {
            return Err(ErrorCode::Malformed);
        }
        let now = self.clock();
        let pairing = self.open_request(identity, id, now).await?;
        let challenge = Challenge { positions, member };
        match self
            .store()
            .challenge_request(id, identity, challenge, now)
            .await?
        {
            Challenged::Taken => Ok(pairing.member),
            Challenged::Already => Err(ErrorCode::NotAllowed),
            Challenged::NotOpen => Err(ErrorCode::UnknownRequest),
        }
    }

    /// The open request `id` of the mailbox of `identity`, which has not
    /// lapsed; `unknown_request` otherwise.
    async fn open_request(
        &self,
        identity: [u8; 32],
        id: RequestId,
        now: u64,
    ) -> Result<Pairing, ErrorCode> {
        let pairing = self.store().pairing(id, now).await?;
        pairing
            .filter(|p| p.identity == identity && !p.wait && p.state == PairingState::Open)
            .ok_or(ErrorCode::UnknownRequest)
    }

    /// `send-pairing`: answers the open wait of `member` for the mailbox the
    /// connection follows, and returns the wait's id. `unknown_request` when
    /// there is none.
    pub async fn send_pairing(
        &self,
        following: Option<[u8; 32]>,
        member: MemberId,
        sealed: Vec<u8>,
    ) -> Result<RequestId, ErrorCode> {
        let identity = following.ok_or(ErrorCode::NotAllowed)?;
        if sealed.len() != SEALED_ANSWER {
            return Err(ErrorCode::Malformed);
        }
        let answered = self
            .store()
            .answer_wait(identity, member, sealed, self.clock())
            .await?;
        answered.ok_or(ErrorCode::UnknownRequest)
    }

    /// `pairing-status`: what became of `member`'s request or wait `id`.
    /// `unknown_request` once it lapsed or was withdrawn, or when `member`
    /// did not post it.
    pub async fn pairing_status(
        &self,
        member: MemberId,
        id: RequestId,
    ) -> Result<Status, ErrorCode> {
        let pairing = self.store().pairing(id, self.clock()).await?;
        let Some(pairing) = pairing.filter(|p| p.member == member) else {
            return Err(ErrorCode::UnknownRequest);
        };
        Ok(match pairing.state {
            PairingState::Open => Status::Open {
                until: pairing.until,
                positions: pairing.challenge.map(|c| c.positions),
            },
            PairingState::Answered(sealed) => Status::Answered(Some(sealed)),
            PairingState::Declined => Status::Answered(None),
        })
    }

    /// `withdraw-pairing`: deletes `member`'s open request or wait `id` at
    /// once, and returns it, so the account's devices that follow learn a
    /// request closed. `unknown_request` when there is no such open one.
    pub async fn withdraw_pairing(
        &self,
        member: MemberId,
        id: RequestId,
    ) -> Result<Pairing, ErrorCode> {
        let withdrawn = self.store().withdraw(id, member, self.clock()).await?;
        withdrawn.ok_or(ErrorCode::UnknownRequest)
    }

    /// Deletes every request and wait that lapsed by the relay's clock, and
    /// returns them, so the devices that follow a mailbox learn which of its
    /// open requests lapsed.
    pub async fn sweep_pairings(&self) -> Result<Vec<Lapsed>, ErrorCode> {
        Ok(self.store().sweep_pairings(self.clock()).await?)
    }

    /// Deletes every request and wait of the identity's mailbox that lapsed
    /// by the relay's clock, and returns them, reading no other mailbox: a
    /// deployment without a timer sweeps each mailbox as it reads it.
    pub async fn sweep_mailbox(&self, identity: [u8; 32]) -> Result<Vec<Lapsed>, ErrorCode> {
        Ok(self.store().sweep_mailbox(identity, self.clock()).await?)
    }

    /// Opens a request (with its sealed bytes) or a wait (without) for 10
    /// minutes, within the limits.
    async fn open(
        &self,
        member: MemberId,
        identity: [u8; 32],
        sealed: Option<Vec<u8>>,
    ) -> Result<Posted, PairingError> {
        let now = self.clock();
        let mut id = [0; 16];
        getrandom::fill(&mut id).map_err(|_| ErrorCode::Unavailable)?;
        let mut posted = Posted {
            id: RequestId(id),
            posted_at: now,
            until: now.saturating_add(PAIRING_LIFETIME),
            replaced: None,
        };
        let new = NewPairing {
            id: posted.id,
            identity,
            member,
            posted_at: now,
            until: posted.until,
            sealed,
        };
        match self.store().open_pairing(new, now).await? {
            Opened::Opened => Ok(posted),
            Opened::Replaced(replaced) => {
                posted.replaced = Some(replaced);
                Ok(posted)
            }
            Opened::MemberBusy => Err(ErrorCode::RateLimited.into()),
            Opened::MailboxFull { oldest_until } => Err(PairingError {
                code: ErrorCode::RateLimited,
                retry_after: Some(oldest_until.saturating_sub(now).div_ceil(1000).max(1)),
            }),
        }
    }

    /// Whether the relay serves the account (RFC 0019, "Which accounts have
    /// a mailbox"; RFC 0015, "How the relay takes it"): its allowlist names
    /// its identity, its admission has not lapsed, or a space the relay
    /// holds has a member the account certified, which the relay knows from
    /// the account key statement it recorded for the identity.
    async fn serves(&self, identity: [u8; 32]) -> Result<bool, ErrorCode> {
        if self.config().allowed_accounts.contains(&identity) {
            return Ok(true);
        }
        let admission = self.store().admission(identity).await?;
        if admission.is_some_and(|record| self.clock() < record.until.saturating_mul(1000)) {
            return Ok(true);
        }
        Ok(self.store().statement(identity).await?.is_some())
    }

    /// The relay's clock, in milliseconds since the Unix epoch.
    fn clock(&self) -> u64 {
        (self.config().clock)()
    }
}
