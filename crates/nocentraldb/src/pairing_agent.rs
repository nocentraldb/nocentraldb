//! Pairing an agent into the spaces the person chose for it, in the same
//! call (RFC 0010, "Which spaces an agent joins"; RFC 0009, "Accounts and
//! devices"; Carsten, 2026-12-12, NOC-925; 2026-12-13, NOC-929).
//!
//! The device that pairs the agent writes, in each chosen space, the
//! membership entry and the key envelope that `members.add` writes, with
//! the certificate it has just signed and the role chosen for that space.
//! Every chosen space must be one this device holds and administers; the
//! checks below run before anything is added or answered.

use std::collections::BTreeSet;

use ncdb_core::keys::MemberPublicKey;
use ncdb_core::membership::{MemberKind, Role as CoreRole};

use super::{Account, PairKind, Paired};
use crate::db::Inner;
use crate::error::{Error, ErrorCode};
use crate::id::SpaceId;
use crate::members::{Invitation, Role};

impl Account<'_> {
    /// Pairs an agent, as [`Account::pair`] does with [`PairKind::Agent`],
    /// and adds it to each of `spaces` with its role before it returns the
    /// [`Paired`], whose `added` holds one `AgentAdded` notice per space it
    /// added and whose `ask_admins` is empty (RFC 0009, "Accounts and
    /// devices"; Carsten, 2026-12-13, NOC-929). With no spaces, the agent
    /// joins none, as with `pair`.
    ///
    /// Every space must be one this device holds and administers: a space
    /// where it is no admin refuses the whole pairing with `NotAllowed`,
    /// and a space it does not hold, the account space, or a space named
    /// twice with `InvalidValue`, before anything is added. An add that
    /// fails fails the call, which returns no answer; the spaces added
    /// before it stay, and pairing again with the same invitation and
    /// spaces adds the rest. On such a retry, a space where the agent
    /// already holds the chosen role counts as done, and one where it holds
    /// another role is refused with `AlreadyMember` before anything is
    /// added; the app changes a role with
    /// [`Members::set_role`](crate::Members::set_role).
    ///
    /// An agent paired through a channel that is not the person's own, its
    /// invitation swapped on the way, reads the chosen spaces' whole
    /// history as soon as the adds reach the relay.
    pub async fn pair_agent(
        &self,
        invitation: &Invitation,
        spaces: &[(SpaceId, Role)],
    ) -> Result<Paired, Error> {
        self.pair_with(PairKind::Agent, invitation, spaces).await
    }
}

/// The spaces of `spaces` the agent of `key` is still missing from, each
/// with its role, after checking that every one of them is a space this
/// device holds and administers, named once, and not the account space;
/// a device's pairing names none (Carsten, 2026-12-13, NOC-929).
pub(super) fn chosen(
    inner: &Inner,
    kind: MemberKind,
    spaces: &[(SpaceId, Role)],
    key: &MemberPublicKey,
    account_key: [u8; 32],
) -> Result<Vec<(SpaceId, Role)>, Error> {
    if spaces.is_empty() {
        return Ok(Vec::new());
    }
    if kind != MemberKind::Agent {
        return Err(Error::new(
            ErrorCode::InvalidValue,
            crate::texts::error::DEVICE_PAIRED_WITH_SPACES,
        ));
    }
    let me = inner.member.key().id();
    let account = crate::account::space(inner);
    let mut named = BTreeSet::new();
    for (space, _) in spaces {
        if !named.insert(*space) {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::agent_space_named_twice(*space),
            ));
        }
        if Some(space.0) == account {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::AGENT_SPACE_IS_ACCOUNT_SPACE,
            ));
        }
        if crate::space::writable(inner, *space).is_err() {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::agent_space_not_held(*space),
            ));
        }
        let role = inner.spaces[&space.0].checks.resolved().role(me);
        if role != Some(CoreRole::Admin) {
            return Err(Error::new(
                ErrorCode::NotAllowed,
                crate::texts::error::agent_space_not_administered(*space),
            ));
        }
    }
    let mut missing = Vec::with_capacity(spaces.len());
    for &(space, role) in spaces {
        let resolved = inner.spaces[&space.0].checks.resolved();
        match resolved.member(key.id()) {
            Some(state) if state.role.is_some() => {
                // Done where it holds the chosen role under this account's
                // certificate; any other role or certificate is refused, so
                // a retry never changes a role without a word.
                let ours = state.certificate.account_key == account_key
                    && state.certificate.kind == kind
                    && state.key == *key
                    && state.role == Some(role.into());
                if !ours {
                    return Err(Error::new(
                        ErrorCode::AlreadyMember,
                        crate::texts::error::ALREADY_MEMBER,
                    ));
                }
            }
            _ => missing.push((space, role)),
        }
    }
    Ok(missing)
}
