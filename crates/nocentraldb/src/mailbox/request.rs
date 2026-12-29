//! The new device's side of a request without a scan (RFC 0019, "A request
//! without a scan", steps 1 to 3 and 7; "In the SDK"): it fetches and
//! checks the account's mailbox record, seals its invitation to the
//! mailbox key and posts it, shows only its two fingerprint words at the
//! positions a device of the account drew, and completes the pairing with
//! the answer that comes back.

use ncdb_core::mailbox::{self as core, MailboxRecord};

use super::pending::{Pending, identity_of, may_ask};
use super::{Message, ask, refused};
use crate::date::Timestamp;
use crate::error::{Error, ErrorCode};
use crate::members::{Fingerprint, Invitation, Notice};
use crate::pairing::Account;
use crate::sync::wire::Answer;

/// A pairing request this database posted through the relay, from
/// [`Account::request_pairing`]. Once a device of the account challenged
/// it, the app shows the two words of [`PairingRequest::challenged`], and
/// nothing else of the fingerprint, for the person to type them into that
/// device.
pub struct PairingRequest {
    pending: Pending,
    until: Timestamp,
    fingerprint: Fingerprint,
}

impl std::fmt::Debug for PairingRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingRequest")
            .field("until", &self.until)
            .finish_non_exhaustive()
    }
}

/// The challenge of a [`PairingRequest`]: the two positions a device of the
/// account drew, counted from 1 and in increasing order, and this
/// database's fingerprint words at them, the only words the app shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairingChallenge {
    positions: [usize; 2],
    words: [&'static str; 2],
}

impl PairingChallenge {
    /// The two positions, counted from 1, in increasing order.
    pub fn positions(&self) -> [usize; 2] {
        self.positions
    }

    /// This database's fingerprint words at the two positions, in their
    /// order, written with the list's own capitals.
    pub fn words(&self) -> [&'static str; 2] {
        self.words
    }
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
        let invitation = {
            let mut inner = self.db.lock();
            may_ask(&mut inner, &identity)?;
            Invitation::of(&inner)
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
        let message = Message::RequestPairing {
            identity,
            sealed: sealed.to_vec(),
        };
        let (pending, until) = Pending::post(db, identity, message).await?;
        Ok(PairingRequest {
            pending,
            until,
            fingerprint: invitation.fingerprint(),
        })
    }
}

impl PairingRequest {
    /// Waits until a device of the account challenged the request, and
    /// gives the two positions it drew with this database's fingerprint
    /// words at them, which the app shows. It resolves the same way when
    /// the database asks the relay after a reconnect. A request that closes
    /// unchallenged fails as [`PairingRequest::completed`] does.
    pub async fn challenged(&self) -> Result<PairingChallenge, Error> {
        let positions = self.pending.challenged().await?.map(usize::from);
        let words = self.fingerprint.words();
        Ok(PairingChallenge {
            positions,
            words: positions.map(|position| words[position - 1]),
        })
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
        self.pending.completed().await
    }

    /// [`PairingRequest::completed`], which gives up with `None` when `stop`
    /// resolves before the request closed; once it closed, it finishes.
    // Only the bridge ends a wait at a close (NOC-1060).
    #[cfg(any(test, feature = "bridge"))]
    pub(crate) async fn completed_unless(
        &self,
        stop: impl Future<Output = ()>,
    ) -> Option<Result<Vec<Notice>, Error>> {
        self.pending.completed_unless(stop).await
    }

    /// Withdraws the request: the relay deletes it, the devices of the
    /// account stop showing it, and [`PairingRequest::completed`] fails
    /// with `PairingExpired`. A request no longer open is `PairingExpired`.
    pub async fn withdraw(&self) -> Result<(), Error> {
        self.pending.withdraw().await
    }
}
