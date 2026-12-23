//! The adds this device owes the new members it answered through the
//! pairing mailbox (RFC 0010, "Pairing the same member again"; pm,
//! 2026-12-19, NOC-935).

use ncdb_core::ids::SpaceId as CoreSpaceId;
use ncdb_core::membership::MemberKind;

use super::{PairKind, Prepared, add_to, prepare};
use crate::db::Inner;
use crate::error::ErrorCode;
use crate::id::SpaceId;
use crate::members::invitation::Form;
use crate::members::{Invitation, Role};

/// Adds the new members this device answered through the pairing mailbox
/// and has not added yet (pm, 2026-12-19, NOC-935): the relay took each
/// answer and closed the request, so the app holds no invitation to pair
/// with again. The device marked each one before it sent the answer, and
/// tries it here, without asking the person, on each open of the database
/// and each connection to the relay, until the add succeeds; then it
/// forgets it. An add that fails stays for the next time. One that can
/// never succeed is forgotten: an invitation that does not read, a member
/// of a kind no device adds to spaces, or a pairing [`Account::prepare`](crate::Account)
/// refuses, such as on a device that no longer holds the account key or
/// for a member that another account certified.
pub(crate) fn add_owed(inner: &mut Inner) {
    let Ok(owed) = inner.view.answered_pairings() else {
        return;
    };
    for (id, bytes) in owed {
        // The spaces chosen for an agent, kept beside the record before
        // the answer went out (NOC-929); ones that do not read can never
        // be added.
        let spaces = inner.view.pairing_spaces(id).map(|spaces| {
            spaces
                .into_iter()
                .map(|(space, role)| (SpaceId(CoreSpaceId(space)), Role::of(role)))
                .collect::<Vec<_>>()
        });
        let done = match (Invitation::read(&bytes), spaces) {
            (Ok(invitation), Ok(spaces)) => add_owed_one(inner, &invitation, &spaces),
            _ => true,
        };
        if done {
            let _ = inner.view.forget_pairing_challenge(id);
        }
    }
}

/// Whether the owed add of `invitation`, an agent's into `spaces`, is done:
/// it succeeded, or it can never succeed.
fn add_owed_one(inner: &mut Inner, invitation: &Invitation, spaces: &[(SpaceId, Role)]) -> bool {
    let kind = match &invitation.form {
        Form::Waiting(MemberKind::Device) | Form::Certified(_) => PairKind::Device,
        Form::Waiting(MemberKind::Agent) => PairKind::Agent,
        Form::Waiting(MemberKind::SubAgent) | Form::SubAgent => return true,
    };
    let Prepared {
        certified,
        plan,
        agent,
        ..
    } = match prepare(inner, kind, invitation, spaces) {
        Ok(prepared) => prepared,
        // A refusal of the pairing stays one; anything else, such as
        // storage that failed, may pass.
        Err(error) => return refusal(error.code()),
    };
    let devices = plan.add.into_iter().map(|(space, _)| (space, Role::Admin));
    devices
        .chain(agent)
        .all(|(space, role)| add_to(inner, space, &certified, role).is_ok())
}

/// Whether `code` refuses a pairing for good, so that trying it again
/// cannot change the outcome.
fn refusal(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::NotAllowed
            | ErrorCode::InvalidValue
            | ErrorCode::InvalidCertificate
            | ErrorCode::AlreadyMember
    )
}
