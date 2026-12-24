//! The account device's side of the one-scan way (RFC 0019, "One scan, the
//! answer through the mailbox", steps 2 and 3; "In the SDK"): after the
//! person scanned the new device's invitation, it pairs it as
//! [`Account::pair`] does, seals the answer to the agreement key it
//! scanned and sends it through the relay to the member the scanned keys
//! give, following the mailbox while it does.

use ncdb_core::mailbox as core;

use super::incoming::{Following, PairedThroughRelay};
use super::{Closed, Message, ask, refused, state};
use crate::error::{Error, ErrorCode};
use crate::id::SpaceId;
use crate::keys;
use crate::members::{Invitation, Role};
use crate::pairing::{Account, PairKind};
use crate::sync::wire::Answer;

impl Account<'_> {
    /// Pairs the new device whose invitation the person scanned, as
    /// [`Account::pair`] does, and sends it the answer through the relay,
    /// sealed to its agreement key (RFC 0019, "One scan, the answer through
    /// the mailbox"). Returns the spaces it added the new device to, each
    /// with its notice, and those whose admins the app asks.
    ///
    /// It fails as [`Account::pair`] does, before anything reaches the
    /// relay; with `PairingExpired` when the new device no longer waits for
    /// an answer from this account; and with `UnknownMailbox` when the
    /// relay does not serve the account. A database that syncs with no
    /// relay is `NotAllowed`. It adds the new device to the spaces only
    /// once the relay took the answer, so a refused answer leaves it in
    /// none. When adding fails after that, the new device holds the answer
    /// and is missing from spaces: [`Account::pair`] with the same
    /// invitation adds it to those, and its answer is not needed (NOC-927).
    pub async fn pair_through_relay(
        &self,
        kind: PairKind,
        invitation: &Invitation,
    ) -> Result<PairedThroughRelay, Error> {
        self.through_relay(kind, invitation, &[]).await
    }

    /// Pairs the agent whose invitation the person scanned, as
    /// [`Account::pair_through_relay`] does, and adds it to each of
    /// `spaces` with its role once the relay took the answer, as
    /// [`Account::pair_agent`] takes them (RFC 0019, "In the SDK"; Carsten,
    /// 2026-12-13, NOC-929). `added` holds one `AgentAdded` notice per
    /// space it added. The spaces are checked as `pair_agent` checks them,
    /// before the answer is sent: a space where this device is no admin
    /// fails with `NotAllowed`, and a space it does not hold, the account
    /// space, or a space named twice with `InvalidValue`, and nothing
    /// reaches the relay. When an add still fails after the relay took the
    /// answer, [`Account::pair_agent`] with the same invitation and spaces
    /// adds the agent to those it is missing from.
    pub async fn pair_agent_through_relay(
        &self,
        invitation: &Invitation,
        spaces: &[(SpaceId, Role)],
    ) -> Result<PairedThroughRelay, Error> {
        self.through_relay(PairKind::Agent, invitation, spaces)
            .await
    }

    /// [`Account::pair_through_relay`] with the spaces chosen for an agent.
    pub(crate) async fn through_relay(
        &self,
        kind: PairKind,
        invitation: &Invitation,
        spaces: &[(SpaceId, Role)],
    ) -> Result<PairedThroughRelay, Error> {
        state(&mut self.db.lock())?;
        // The device follows the mailbox while it sends the answer: only a
        // follower may send one (RFC 0019, "Who reads and who posts").
        let _following = Following::new(&self.db.inner);
        // The answer goes out before anything is added: the relay takes it
        // only while the scanned member waits for this account, so a code
        // scanned by mistake makes nobody a member (NOC-927).
        let prepared = self.prepare(kind, invitation, spaces)?;
        let identity = match &self.db.lock().account {
            keys::Account::Holds { statement, .. } => statement.recovery_key,
            _ => {
                return Err(Error::new(
                    ErrorCode::NotAllowed,
                    crate::texts::error::PAIR_NEEDS_ACCOUNT_KEY,
                ));
            }
        };
        let sealed = core::seal_answer(&invitation.key, &identity, &prepared.answer.0.to_bytes())
            .map_err(|_| {
            Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::ACCOUNT_KEY_NOT_SEALABLE,
            )
        })?;
        let message = Message::SendPairing {
            member: invitation.key.id().0,
            sealed: sealed.to_vec(),
        };
        match ask(&self.db.inner, message).await? {
            // The relay holds no open wait of the scanned member for this
            // account (RFC 0019, "In the protocol").
            Answer::Error { code, .. } if code == "unknown_request" => {
                Err(Closed::NotWaiting.error())
            }
            Answer::Error { code, .. } => Err(refused(&code)),
            _ => {
                let (added, ask_admins) = self.commit(prepared).await?;
                Ok(PairedThroughRelay { added, ask_admins })
            }
        }
    }
}
