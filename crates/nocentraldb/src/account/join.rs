//! Which spaces a new device of the account joins when a device of the
//! account pairs it, and which it is missing from (RFC 0010, "Which spaces
//! a new device joins"; "Adding a device or an agent to an account").

use ncdb_core::membership::{MemberKind, Role as CoreRole};

use crate::db::{Db, Inner};
use crate::error::{Error, ErrorCode};
use crate::id::SpaceId;
use crate::members::{Invitation, Role};

/// The spaces a new device of the account joins when this device pairs
/// it, and those whose admins the app asks (RFC 0010, "Which spaces a new
/// device joins").
#[derive(Default)]
pub(crate) struct Plan {
    /// Each space where this device is an admin, and whether it is an app
    /// space: the account space joins too, without a notice.
    pub(crate) add: Vec<(SpaceId, bool)>,
    /// The app spaces of the account where this device is no admin: the
    /// ones it holds, and those the account space records for the
    /// account's other devices that it does not hold.
    pub(crate) ask_admins: Vec<SpaceId>,
}

pub(crate) fn spaces_to_join(inner: &Inner) -> Result<Plan, Error> {
    let me = inner.member.key().id();
    let account_space = super::space(inner);
    // The spaces where a device of the account other than this one is an
    // admin, by the account space's `memberships` records (RFC 0010, "The
    // account space"): that device adds the new one, so the app asks no
    // one. A space with no record of an admin falls back to being listed.
    let records = match account_space {
        Some(_) => super::memberships(inner)?,
        None => Vec::new(),
    };
    let administered = |space: &ncdb_core::ids::SpaceId| {
        records.iter().any(|record| {
            record.space == space.0 && record.member != me.0 && record.role == Role::Admin
        })
    };
    let mut plan = Plan::default();
    for (space, state) in &inner.spaces {
        let account = Some(*space) == account_space;
        if !account && state.checks.model_id() != Some(inner.model_id) {
            continue;
        }
        let role = state.checks.resolved().role(me);
        if role == Some(CoreRole::Admin) {
            plan.add.push((SpaceId(*space), !account));
        } else if role.is_some() && !account && !administered(space) {
            plan.ask_admins.push(SpaceId(*space));
        }
    }
    for record in &records {
        let space = ncdb_core::ids::SpaceId(record.space);
        if record.member != me.0 && !inner.spaces.contains_key(&space) && !administered(&space) {
            plan.ask_admins.push(SpaceId(space));
        }
    }
    plan.ask_admins.sort();
    plan.ask_admins.dedup();
    Ok(plan)
}

/// Whether the member of `certified` is now a member of `space` under a
/// certificate of the account that signed `certified`, of its kind, as
/// [`missing`] counts a space as done; `AlreadyMember` when it is a
/// member under another certificate.
pub(crate) fn done(db: &Db, space: SpaceId, certified: &Invitation) -> Result<bool, Error> {
    let certificate = certified
        .certificate()
        .expect("pairing certifies the member");
    let inner = db.lock();
    let left = missing(
        &inner,
        vec![(space, true)],
        &certified.key,
        certificate.account_key,
        certificate.kind,
    )?;
    Ok(left.is_empty())
}

/// The spaces of `add` the member of `key` is still missing from. A
/// space where it is a member under a certificate of this account's key
/// `account_key`, of the kind it is paired as, is done; one where it is a
/// member under any other certificate refuses the whole pairing with
/// `AlreadyMember`, before any space is added (RFC 0010, "Adding a device
/// or an agent to an account"; NOC-907).
pub(crate) fn missing(
    inner: &Inner,
    add: Vec<(SpaceId, bool)>,
    key: &ncdb_core::keys::MemberPublicKey,
    account_key: [u8; 32],
    kind: MemberKind,
) -> Result<Vec<(SpaceId, bool)>, Error> {
    let mut missing = Vec::with_capacity(add.len());
    for (space, app) in add {
        let resolved = inner.spaces[&space.0].checks.resolved();
        match resolved.member(key.id()) {
            Some(state) if state.role.is_some() => {
                let ours = state.certificate.account_key == account_key
                    && state.certificate.kind == kind
                    && state.key == *key;
                if !ours {
                    return Err(Error::new(
                        ErrorCode::AlreadyMember,
                        crate::texts::error::ALREADY_MEMBER,
                    ));
                }
            }
            _ => missing.push((space, app)),
        }
    }
    Ok(missing)
}
