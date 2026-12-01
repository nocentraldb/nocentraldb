//! Every space of the member, through `db.spaces.list()` (RFC 0009,
//! "Spaces" and "Spaces of another model"): each space the copy holds,
//! with the member's role in it and whether it is of the lock's model, and
//! each space it is still joining (RFC 0006, "A space being joined").

use futures_core::Stream;

use crate::db::Inner;
use crate::error::Error;
use crate::id::SpaceId;
use crate::members::Role;
use crate::space::Spaces;

/// One space of the member, from [`Spaces::list`].
///
/// It is `#[non_exhaustive]` (Carsten, 2026-11-29, NOC-654), so a field
/// added later breaks no app: an app reads its fields and does not build
/// one.
///
/// ```compile_fail
/// let info = nocentraldb::SpaceInfo {
///     id: "00000000000000000000000000000000".parse().unwrap(),
///     role: None,
///     joining: false,
///     model: Some(nocentraldb::SpaceModel::Ours),
/// };
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct SpaceInfo {
    /// The space id.
    pub id: SpaceId,
    /// The member's current role in the space, from the membership the
    /// copy folded: `None` once the member was removed, or while no
    /// membership entry of the member has been folded yet. A member the
    /// relay answered `not_member` or `removed_member` for the space is
    /// removed, even though the relay serves it no removal to fold.
    pub role: Option<Role>,
    /// Whether the member is still joining the space: the relay named it,
    /// but the copy holds no space key yet that opens the `model.id` its
    /// genesis names (RFC 0006, "A space being joined"). [`Spaces::get`]
    /// answers `NotFound` for it until it opens.
    pub joining: bool,
    /// Whether the space is of the lock's model; `None` while the member
    /// is joining it, since the genesis carries its `model.id` sealed.
    pub model: Option<SpaceModel>,
}

/// Whether a space is of the lock's model (RFC 0009, "Spaces of another
/// model").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpaceModel {
    /// The space's genesis names the lock's `model.id`.
    Ours,
    /// The space's genesis names another `model.id`.
    Another,
}

impl SpaceModel {
    /// Whether the `model.id` a genesis names, `space`, is the lock's,
    /// `lock`.
    pub(crate) fn of(space: [u8; 16], lock: [u8; 16]) -> SpaceModel {
        match space == lock {
            true => SpaceModel::Ours,
            false => SpaceModel::Another,
        }
    }
}

impl Spaces<'_> {
    /// Every space the copy holds, in the order of their ids. A space the
    /// relay named in `welcome` or `added` is listed from then on: as
    /// joining, with no model, until the copy holds its genesis and a space
    /// key that opens the `model.id` the genesis names, while
    /// [`Spaces::get`] answers `NotFound` for it; and as open from then on
    /// (Carsten, 2026-11-29, NOC-637, NOC-654). A space the member is
    /// removed from before it opens leaves the list, since it can never
    /// open (NOC-706).
    pub async fn list(&self) -> Result<Vec<SpaceInfo>, Error> {
        Ok(list(&self.db.lock()))
    }

    /// Follows the space list (Carsten, 2026-11-12, NOC-241): the stream
    /// yields the list [`Spaces::list`] gives at once, then each new list
    /// when a space is added, left or removed, or the member's role in one
    /// changes, as when another device shares a space with this member. A
    /// list that did not change is not yielded again. Dropping the stream
    /// stops it.
    pub fn subscribe(&self) -> impl Stream<Item = Vec<SpaceInfo>> + Unpin + use<> {
        crate::sync::follow(&self.db.inner, list)
    }
}

/// The space list holds no reading of the clock.
impl crate::sync::Same for Vec<SpaceInfo> {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

#[cfg(any(test, feature = "bridge"))]
impl Spaces<'_> {
    /// The list now, and a [`Watch`](crate::sync::Watch) of it from now
    /// on, for the bridge's events (NOC-315).
    pub(crate) fn watch(&self) -> (Vec<SpaceInfo>, crate::sync::Watch<Vec<SpaceInfo>>) {
        crate::sync::watch(&self.db.inner, list)
    }
}

/// Every space of `inner` [`Spaces::list`] lists, in the order of their ids:
/// the account space is no app space, so it is left out (RFC 0010, "The
/// account space"). An account space the member is still joining cannot be
/// told from an app space yet, since its genesis seals the `model.id`, so
/// it is listed as joining until it opens. A space the member was removed
/// from while it was still joining is left out too, since it can never
/// open (NOC-706): the relay answered `not_member` or `removed_member` for
/// it, or the copy folded the member's removal.
fn list(inner: &Inner) -> Vec<SpaceInfo> {
    let member = inner.member.key().id();
    let account = crate::account::id();
    inner
        .spaces
        .iter()
        .filter(|(_, state)| state.checks.model_id() != Some(account))
        .filter_map(|(&space, state)| {
            let model = state
                .checks
                .model_id()
                .map(|model| SpaceModel::of(model, inner.model_id));
            let resolved = state.checks.resolved();
            let removed = crate::sync::stopped(inner, space)
                || (resolved.role(member).is_none() && resolved.member(member).is_some());
            let joining = model.is_none();
            if joining && removed {
                return None;
            }
            Some(SpaceInfo {
                id: SpaceId(space),
                role: match removed {
                    true => None,
                    false => resolved.role(member).map(Role::of),
                },
                joining,
                model,
            })
        })
        .collect()
}
