//! The account's devices follow each other into its spaces for the
//! account's whole life (RFC 0010, "Which spaces a device of the account
//! joins"; NOC-979). Whenever this device is an admin of an app space and
//! another device of the account was never a member of it, this device
//! adds the other one, with the role the account's devices hold there,
//! which is admin, as a pairing does. It runs with every reconcile: after
//! this device creates a space, after a fold that added it to one, and at
//! open, so a space a pairing missed is added too.
//!
//! The other devices are the account space's members: each holds a device
//! certificate of the account's current account key there, which the
//! account space's membership checked when the device was added. So no
//! invitation and no fingerprint is needed. A device the account space
//! marks removed is left out, as are agents, which are never members of
//! the account space: an agent joins no space automatically. A device
//! that was a member of the space and is no longer, because an admin
//! removed it or it left, is not added again: someone decided that.

use ncdb_core::ids::{MemberId, SpaceId as CoreSpaceId};
use ncdb_core::membership::{MemberKind, Role as CoreRole};

use super::{member_rows, space};
use crate::db::Inner;
use crate::error::Error;
use crate::id::SpaceId;
use crate::keys;
use crate::members::invitation::Form;
use crate::members::{AddMember, Invitation, Role};

/// Adds each other device of the account to each app space this device
/// administers and that device was never a member of, and returns the
/// spaces and devices it added, in the order of the spaces' ids. A space
/// this device cannot write into now, as one the relay stopped, keeps
/// the device out until the next reconcile.
pub(super) fn add_devices(inner: &mut Inner) -> Result<Vec<(SpaceId, MemberId)>, Error> {
    let devices = devices(inner)?;
    if devices.is_empty() {
        return Ok(Vec::new());
    }
    let me = inner.member.key().id();
    let app = inner.model_id;
    let administered: Vec<CoreSpaceId> = inner
        .spaces
        .iter()
        .filter(|(_, state)| state.checks.model_id() == Some(app))
        .filter(|(_, state)| state.checks.resolved().role(me) == Some(CoreRole::Admin))
        .map(|(space, _)| *space)
        .collect();
    let mut added = Vec::new();
    for space in administered {
        for device in &devices {
            let member = device.key.id();
            let never = inner.spaces[&space]
                .checks
                .resolved()
                .member(member)
                .is_none();
            if !never {
                continue;
            }
            let options = AddMember {
                role: Role::Admin,
                fingerprint: None,
            };
            if crate::members::add(inner, SpaceId(space), device, options).is_ok() {
                added.push((SpaceId(space), member));
            }
        }
    }
    Ok(added)
}

/// The account's other devices, as invitations with the certificate the
/// account space holds for each: current members of the account space
/// with a device certificate of this database's account key, not marked
/// removed. Empty on a database that holds no account key.
fn devices(inner: &Inner) -> Result<Vec<Invitation>, Error> {
    let keys::Account::Holds { key, .. } = &inner.account else {
        return Ok(Vec::new());
    };
    let account_key = key.verifying_key().to_bytes();
    let Some(account) = space(inner) else {
        return Ok(Vec::new());
    };
    let me = inner.member.key().id();
    let removed: Vec<[u8; 32]> = member_rows(inner)?
        .into_values()
        .filter(|record| record.removed)
        .map(|record| record.member)
        .collect();
    let resolved = inner.spaces[&account].checks.resolved();
    Ok(resolved
        .members()
        .filter(|(member, _)| *member != me && !removed.contains(&member.0))
        .filter_map(|(member, _)| resolved.member(member))
        .filter(|state| {
            state.certificate.kind == MemberKind::Device
                && state.certificate.account_key == account_key
        })
        .map(|state| Invitation {
            key: state.key,
            form: Form::Certified(state.certificate.clone()),
        })
        .collect())
}
