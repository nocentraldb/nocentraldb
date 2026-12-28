//! `Account::spaces` (RFC 0010, "The account space"; NOC-1048): the
//! account's app spaces as the account space records them, its membership
//! records of the account's devices, each with whether this device holds
//! it, and whether the account space itself has caught up with the relay.
//! A new device of the account waits on it until it holds every space the
//! account belongs to, instead of guessing from a quiet sync.

use futures_core::Stream;
use ncdb_core::ids::SpaceId as CoreSpaceId;

use super::Kind;
use crate::db::{Db, Inner};
use crate::error::Error;
use crate::id::SpaceId;
use crate::pairing::Account;

/// The account's spaces, from [`Account::spaces`].
#[derive(Debug)]
pub struct AccountSpaces<'a> {
    db: &'a Db,
}

/// What [`AccountSpaces::current`] gives.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AccountSpaceList {
    /// The app spaces the account space records a membership of one of
    /// the account's devices for, which the account has not removed, in
    /// the order of their ids, each once.
    pub spaces: Vec<AccountSpace>,
    /// Whether the account space has caught up with the relay: a pull
    /// reached the relay's head in this relay epoch since the database
    /// opened, and nothing the relay holds of it waits to be folded, as
    /// its [`SpaceStatus`](crate::SpaceStatus) reads
    /// `initial_sync_complete` and `behind` of 0. `false` without a relay,
    /// and while the copy holds no account space.
    pub caught_up: bool,
}

/// One of the account's spaces, in an [`AccountSpaceList`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AccountSpace {
    /// The space id.
    pub id: SpaceId,
    /// Whether this device holds the space: it is a member, and the space
    /// is open, of the app's model, as [`Spaces::get`](crate::Spaces::get)
    /// opens it.
    pub held: bool,
}

impl Account<'_> {
    /// The account's app spaces as the account space records them, each
    /// with whether this device holds it, and whether the account space
    /// has caught up with the relay (NOC-1048). A new device waits until
    /// `caught_up` is true and every listed space is `held`: then it holds
    /// every space the account's devices recorded. A space whose admins
    /// are not of the account comes only once one of them adds the device.
    /// The list is empty while the copy holds no account space, and for an
    /// agent, which keeps none.
    pub fn spaces(&self) -> AccountSpaces<'_> {
        AccountSpaces { db: self.db }
    }
}

impl AccountSpaces<'_> {
    /// The list now. A view that cannot be read fails with `StorageFailed`.
    pub fn current(&self) -> Result<AccountSpaceList, Error> {
        read(&self.db.lock())
    }

    /// Follows the list: the stream yields it at once, and again whenever
    /// a space is recorded or its record goes, a space arrives or leaves,
    /// or `caught_up` changes. A view that cannot be read yields an empty
    /// list that has not caught up. Dropping the stream stops it.
    pub fn subscribe(&self) -> impl Stream<Item = AccountSpaceList> + Unpin + use<> {
        crate::sync::follow(&self.db.inner, read_or_empty)
    }
}

#[cfg(any(test, feature = "bridge"))]
impl AccountSpaces<'_> {
    /// The list now, and a [`Watch`](crate::sync::Watch) of it from now
    /// on, for the bridge's events.
    pub(crate) fn watch(&self) -> (AccountSpaceList, crate::sync::Watch<AccountSpaceList>) {
        crate::sync::watch(&self.db.inner, read_or_empty)
    }
}

impl crate::sync::Same for AccountSpaceList {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

/// [`read`], with a view that cannot be read as an empty list.
fn read_or_empty(inner: &Inner) -> AccountSpaceList {
    read(inner).unwrap_or(AccountSpaceList {
        spaces: Vec::new(),
        caught_up: false,
    })
}

/// The account's spaces in the database `inner`.
pub(crate) fn read(inner: &Inner) -> Result<AccountSpaceList, Error> {
    let Some(account_space) = super::space(inner) else {
        return Ok(AccountSpaceList {
            spaces: Vec::new(),
            caught_up: false,
        });
    };
    let devices: Vec<[u8; 32]> = super::members(inner)?
        .into_iter()
        .filter(|record| record.kind == Kind::Device && !record.removed)
        .map(|record| record.member)
        .collect();
    let mut ids: Vec<[u8; 16]> = super::memberships(inner)?
        .into_iter()
        .filter(|record| devices.contains(&record.member))
        .map(|record| record.space)
        .filter(|space| *space != account_space.0)
        .collect();
    ids.sort();
    ids.dedup();
    let spaces = ids
        .into_iter()
        .map(|space| AccountSpace {
            id: SpaceId(CoreSpaceId(space)),
            held: held(inner, CoreSpaceId(space)),
        })
        .collect();
    let (pulled, behind) = crate::sync::progress(inner, account_space);
    Ok(AccountSpaceList {
        spaces,
        caught_up: pulled && behind == 0,
    })
}

/// Whether this device holds `space`: a member of it, and the space open
/// under the app's model.
fn held(inner: &Inner, space: CoreSpaceId) -> bool {
    let Some(state) = inner.spaces.get(&space) else {
        return false;
    };
    let me = inner.member.key().id();
    state.checks.model_id() == Some(inner.model_id)
        && state.checks.resolved().role(me).is_some()
        && !crate::sync::stopped(inner, space)
}
