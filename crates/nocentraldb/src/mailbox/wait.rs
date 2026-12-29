//! The new device's side of the one-scan way (RFC 0019, "One scan, the
//! answer through the mailbox", steps 1 and 4; "In the SDK"): it tells the
//! relay that it waits for an answer from the account the app named, shows
//! its invitation for a device of the account to scan, and completes the
//! pairing with the answer that comes back. It posts nothing to the
//! mailbox, so the account's devices see no request.

use super::Message;
use super::pending::{Pending, identity_of, may_ask};
use crate::date::Timestamp;
use crate::error::Error;
use crate::members::Notice;
use crate::pairing::Account;

/// This database's wait for an answer through the relay, from
/// [`Account::wait_for_pairing`]. The app shows the invitation of
/// [`crate::Db::invitation`] as a QR code beside it.
pub struct PairingWait {
    pending: Pending,
    until: Timestamp,
}

impl std::fmt::Debug for PairingWait {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingWait")
            .field("until", &self.until)
            .finish_non_exhaustive()
    }
}

impl Account<'_> {
    /// Tells the relay that this database waits for an answer from the
    /// account whose identity is `identity`, 64 hexadecimal digits, after a
    /// device of the account scanned its invitation (RFC 0019, "One scan,
    /// the answer through the mailbox"). The new device takes an answer
    /// only from that account.
    ///
    /// An identity that is not 64 hexadecimal digits is `InvalidValue`,
    /// before anything reaches the relay; a relay that does not serve the
    /// account is `UnknownMailbox`. A database opened without a relay, one
    /// that is already of the account, and an agent or a sub-agent that
    /// holds a certificate are `NotAllowed`, and so is a wait while this
    /// database's request or wait is open, before anything reaches the
    /// relay. While the relay cannot be reached, the call waits for it.
    pub async fn wait_for_pairing(&self, identity: &str) -> Result<PairingWait, Error> {
        let identity = identity_of(identity)?;
        may_ask(&mut self.db.lock(), &identity)?;
        let message = Message::WaitPairing { identity };
        let (pending, until) = Pending::post(&self.db.inner, identity, message).await?;
        Ok(PairingWait { pending, until })
    }
}

impl PairingWait {
    /// When the wait lapses, by the relay's clock: 10 minutes after the
    /// relay accepted it.
    pub fn until(&self) -> Timestamp {
        self.until
    }

    /// Waits until a device of the account sent the answer, then completes
    /// the pairing as [`Account::complete_pairing`] does and gives its
    /// notices. A wait that lapsed or was withdrawn fails with
    /// `PairingExpired`. An answer that is not of the account this database
    /// waits for, or does not open for it, is `InvalidCertificate` and
    /// changes nothing.
    pub async fn completed(&self) -> Result<Vec<Notice>, Error> {
        self.pending.completed().await
    }

    /// [`PairingWait::completed`], which gives up with `None` when `stop`
    /// resolves before the request closed; once it closed, it finishes.
    // Only the bridge ends a wait at a close (NOC-1060).
    #[cfg(any(test, feature = "bridge"))]
    pub(crate) async fn completed_unless(
        &self,
        stop: impl Future<Output = ()>,
    ) -> Option<Result<Vec<Notice>, Error>> {
        self.pending.completed_unless(stop).await
    }

    /// Withdraws the wait: the relay deletes it, and
    /// [`PairingWait::completed`] fails with `PairingExpired`. A wait no
    /// longer open is `PairingExpired`.
    pub async fn withdraw(&self) -> Result<(), Error> {
        self.pending.withdraw().await
    }
}
