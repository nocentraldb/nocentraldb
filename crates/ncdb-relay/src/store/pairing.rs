//! The backend interface of an account's pairing mailbox (RFC 0019, "In the
//! backend"): what a backend stores for pairing through the relay. As for
//! the log, a backend only stores; every check runs in the relay core
//! first.
//!
//! The rules every backend keeps, which [`crate::conformance::pairing`]
//! tests:
//!
//! - **A record is kept only when it is newer**: written only when none is
//!   stored for its identity or its statement number is higher than the
//!   stored one's.
//! - **The limits and the write are one atomic step**: a request or a wait
//!   is written only when its member has no open one anywhere and its
//!   mailbox holds fewer than [`MAILBOX_PLACES`] open ones. A new request
//!   or wait takes the place of its member's open one: the open one is
//!   deleted in the same step and does not count against the mailbox.
//! - **A pairing closes once**: an answer, a decline or a withdrawal
//!   applies only while it is open, in one atomic step.
//! - **A request is challenged once**: its positions and the member that
//!   challenged it are set only while it is open and has none, in one
//!   atomic step, and a challenged request closes only for that member.
//! - **A lapsed one is gone**: a request or a wait past its until is read
//!   as absent and counts against no limit, and a sweep deletes it.
//!
//! The relay keeps these apart from [`RelayStore`], so that a backend that
//! does not serve pairing yet still serves everything else.

use std::fmt;
use std::future::Future;

use ncdb_core::ids::MemberId;

use super::{RelayStore, StoreError};

/// How many open requests and waits one mailbox holds (RFC 0019, "Who
/// reads and who posts"; Carsten, 2026-11-28, NOC-599).
pub const MAILBOX_PLACES: usize = 8;

/// The id the relay gives a request or a wait: 16 random bytes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(pub [u8; 16]);

/// A mailbox record as a backend keeps it: its statement number, which
/// decides whether a newer one replaces it, and its canonical bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredRecord {
    /// The number of the account key statement the record carries.
    pub number: u64,
    /// The record's canonical CBOR map.
    pub bytes: Vec<u8>,
}

/// A request or a wait the core opens.
#[derive(Clone, PartialEq, Eq)]
pub struct NewPairing {
    /// Its id.
    pub id: RequestId,
    /// The account it is for, by its identity.
    pub identity: [u8; 32],
    /// The member that posted it or waits.
    pub member: MemberId,
    /// When the relay accepted it, in milliseconds since the Unix epoch.
    pub posted_at: u64,
    /// When it lapses, in milliseconds since the Unix epoch.
    pub until: u64,
    /// The sealed request; none for a wait.
    pub sealed: Option<Vec<u8>>,
}

/// The challenge of a request (RFC 0019, "The challenge"): the two
/// positions a device of the account drew, and the member that drew them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Challenge {
    /// The two positions, different, from 1 to 32, increasing.
    pub positions: [u8; 2],
    /// The member that challenged the request.
    pub member: MemberId,
}

/// What challenging a request did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Challenged {
    /// The challenge is stored.
    Taken,
    /// The request has a challenge already. Nothing was stored.
    Already,
    /// No open request of that id and identity has not lapsed. Nothing was
    /// stored.
    NotOpen,
}

/// Where a request or a wait stands.
#[derive(Clone, PartialEq, Eq)]
pub enum PairingState {
    /// Neither answered nor declined.
    Open,
    /// Answered with these sealed bytes.
    Answered(Vec<u8>),
    /// Declined. A declined request keeps no sealed bytes.
    Declined,
}

/// A request or a wait as a backend holds it.
#[derive(Clone, PartialEq, Eq)]
pub struct Pairing {
    /// Its id.
    pub id: RequestId,
    /// The account it is for.
    pub identity: [u8; 32],
    /// The member that posted it or waits.
    pub member: MemberId,
    /// When the relay accepted it.
    pub posted_at: u64,
    /// When it lapses.
    pub until: u64,
    /// Whether it is a wait rather than a request.
    pub wait: bool,
    /// The sealed request while it is open or answered; none for a wait and
    /// for a declined request.
    pub sealed: Option<Vec<u8>>,
    /// Where it stands.
    pub state: PairingState,
    /// Its challenge, once a device of the account challenged it; none for
    /// a wait.
    pub challenge: Option<Challenge>,
}

/// How an open request or wait closes.
#[derive(Clone, PartialEq, Eq)]
pub enum Close {
    /// With these sealed answer bytes.
    Answer(Vec<u8>),
    /// Declined, which only a request can be.
    Decline,
}

/// The open request or wait of a member that its new one took the place of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Replaced {
    /// Its id.
    pub id: RequestId,
    /// The account it was for.
    pub identity: [u8; 32],
    /// Whether it was a wait, which the account's devices were never shown.
    pub wait: bool,
}

/// What opening a request or a wait did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    /// It is stored.
    Opened,
    /// It is stored, and its member's open request or wait, which it took
    /// the place of, is deleted with its challenge.
    Replaced(Replaced),
    /// Its member's open request or wait could not be read to replace it.
    /// Nothing was stored.
    MemberBusy,
    /// The mailbox holds [`MAILBOX_PLACES`] open ones. Nothing was stored.
    MailboxFull {
        /// When the oldest of them lapses.
        oldest_until: u64,
    },
}

/// A request or a wait a sweep deleted because it lapsed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Lapsed {
    /// Its id.
    pub id: RequestId,
    /// The account it was for.
    pub identity: [u8; 32],
    /// Whether it was a wait.
    pub wait: bool,
    /// Whether it was still open, neither answered nor declined.
    pub open: bool,
}

/// What a backend stores for the pairing mailbox (RFC 0019, "In the
/// backend"). Every `now` is the relay's clock in milliseconds since the
/// Unix epoch; a request or a wait whose until is at or before `now` has
/// lapsed.
pub trait PairingStore: RelayStore {
    /// The mailbox record stored for the identity, if any.
    fn mailbox_record(
        &self,
        identity: [u8; 32],
    ) -> impl Future<Output = Result<Option<StoredRecord>, StoreError>> + Send;

    /// Stores `record` for the identity if and only if none is stored or
    /// its number is higher than the stored one's: one atomic step.
    /// Whether it stored it.
    fn put_mailbox_record(
        &self,
        identity: [u8; 32],
        record: StoredRecord,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Stores a new request or wait if and only if its member has no open
    /// one that has not lapsed, for any identity, and its identity's
    /// mailbox holds fewer than [`MAILBOX_PLACES`] such: one atomic step.
    /// A new request or wait whose member has an open one, for any
    /// identity, deletes that one with its challenge in the same step, and
    /// the mailbox's count leaves it out. Nothing changes when the mailbox
    /// is full.
    fn open_pairing(
        &self,
        pairing: NewPairing,
        now: u64,
    ) -> impl Future<Output = Result<Opened, StoreError>> + Send;

    /// The request or wait of this id, if it has not lapsed.
    fn pairing(
        &self,
        id: RequestId,
        now: u64,
    ) -> impl Future<Output = Result<Option<Pairing>, StoreError>> + Send;

    /// The identity's open requests that have not lapsed, without its
    /// waits, in the order they were posted.
    fn open_requests(
        &self,
        identity: [u8; 32],
        now: u64,
    ) -> impl Future<Output = Result<Vec<Pairing>, StoreError>> + Send;

    /// Sets the challenge of the open request of this id and identity that
    /// has not lapsed, if and only if it has none: one atomic step.
    fn challenge_request(
        &self,
        id: RequestId,
        identity: [u8; 32],
        challenge: Challenge,
        now: u64,
    ) -> impl Future<Output = Result<Challenged, StoreError>> + Send;

    /// Closes the open request of this id and identity that has not lapsed
    /// and that no member other than `by` challenged, with an answer or a
    /// decline: one atomic step. A decline deletes its sealed bytes.
    /// Whether it closed it.
    fn close_request(
        &self,
        id: RequestId,
        identity: [u8; 32],
        by: MemberId,
        close: Close,
        now: u64,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Answers the open wait of `member` for the identity that has not
    /// lapsed: one atomic step. Its id, or none when there is no such wait.
    fn answer_wait(
        &self,
        identity: [u8; 32],
        member: MemberId,
        sealed: Vec<u8>,
        now: u64,
    ) -> impl Future<Output = Result<Option<RequestId>, StoreError>> + Send;

    /// Deletes the open request or wait of this id that `member` posted and
    /// that has not lapsed: one atomic step. What it deleted, if anything.
    fn withdraw(
        &self,
        id: RequestId,
        member: MemberId,
        now: u64,
    ) -> impl Future<Output = Result<Option<Pairing>, StoreError>> + Send;

    /// Deletes every request and wait that lapsed at or before `now`, and
    /// returns them.
    fn sweep_pairings(
        &self,
        now: u64,
    ) -> impl Future<Output = Result<Vec<Lapsed>, StoreError>> + Send;

    /// Deletes every request and wait of the identity's mailbox that lapsed
    /// at or before `now`, and returns them. It reads that mailbox only,
    /// whatever the others hold.
    fn sweep_mailbox(
        &self,
        identity: [u8; 32],
        now: u64,
    ) -> impl Future<Output = Result<Vec<Lapsed>, StoreError>> + Send;
}

/// Debug output shows ids, members, times and sizes: never sealed bytes or a
/// record's bytes (RFC 0019, "What the relay sees").
mod debug {
    use super::*;

    fn hex(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
        bytes.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }

    struct Hex<'a>(&'a [u8]);

    impl fmt::Debug for Hex<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            hex(f, self.0)
        }
    }

    impl fmt::Debug for RequestId {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("RequestId(")?;
            hex(f, &self.0)?;
            f.write_str(")")
        }
    }

    impl fmt::Debug for StoredRecord {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("StoredRecord")
                .field("number", &self.number)
                .field("len", &self.bytes.len())
                .finish()
        }
    }

    impl fmt::Debug for NewPairing {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("NewPairing")
                .field("id", &self.id)
                .field("identity", &Hex(&self.identity))
                .field("member", &self.member)
                .field("posted_at", &self.posted_at)
                .field("until", &self.until)
                .field("sealed_len", &self.sealed.as_ref().map(Vec::len))
                .finish()
        }
    }

    impl fmt::Debug for PairingState {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                PairingState::Open => f.write_str("Open"),
                PairingState::Answered(sealed) => write!(f, "Answered({} bytes)", sealed.len()),
                PairingState::Declined => f.write_str("Declined"),
            }
        }
    }

    impl fmt::Debug for Pairing {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("Pairing")
                .field("id", &self.id)
                .field("identity", &Hex(&self.identity))
                .field("member", &self.member)
                .field("posted_at", &self.posted_at)
                .field("until", &self.until)
                .field("wait", &self.wait)
                .field("sealed_len", &self.sealed.as_ref().map(Vec::len))
                .field("state", &self.state)
                .field("challenge", &self.challenge)
                .finish()
        }
    }

    impl fmt::Debug for Close {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Close::Answer(sealed) => write!(f, "Answer({} bytes)", sealed.len()),
                Close::Decline => f.write_str("Decline"),
            }
        }
    }

    impl fmt::Debug for Lapsed {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("Lapsed")
                .field("id", &self.id)
                .field("identity", &Hex(&self.identity))
                .field("wait", &self.wait)
                .field("open", &self.open)
                .finish()
        }
    }
}
