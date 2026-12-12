//! The causal version of objects (RFC 0009, "The causal version of
//! objects"; NOC-827): `Space::version(ids)` gives the version of the
//! objects with these ids in the space, and `Space::compare(&a, &b)` how
//! two versions stand. The core computes both from the dependencies the
//! copy holds (`ncdb_core::causal`).

use std::fmt;
use std::str::FromStr;

use ncdb_core::causal;

use crate::db::{Inner, lock};
use crate::error::{Error, ErrorCode};
use crate::id::{ObjectId, SpaceId};
use crate::space::Space;

/// The causal version of objects of one space: what the app stores in the
/// object it derives from them, as its text. Its text is `v1.` and
/// unpadded base64url of the space id and the ids of the latest changes
/// that write the objects, sorted by their bytes; the same read changes
/// give the same text on every member, in both SDKs. A change a copy
/// holds but cannot read yet counts like one it has not received, so an
/// app compares versions with [`Space::compare`], not by their text. The
/// app reads nothing else from it.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Version(causal::Version);

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Debug for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Reads the text a version gives; any other text fails with
/// `InvalidValue`.
impl FromStr for Version {
    type Err = Error;

    fn from_str(text: &str) -> Result<Version, Error> {
        text.parse()
            .map(Version)
            .map_err(|_| Error::new(ErrorCode::InvalidValue, crate::texts::error::NOT_AVERSION))
    }
}

/// How one version stands to another (RFC 0009, "The causal version of
/// objects").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Order {
    /// Every change the first names is one the second names or happened
    /// before one of them, and they are not equal: the second holds
    /// changes the first misses.
    Before,
    /// The other way round.
    After,
    /// Both name the same changes.
    Equal,
    /// Each names a change the other neither names nor follows: each
    /// misses changes of the other.
    Concurrent,
    /// This copy cannot tell: it does not hold a change one of them names,
    /// or the walk between them needs a dependency it does not hold, or
    /// holds parked or rejected. After sync the same call may answer.
    Unknown,
}

impl From<causal::Order> for Order {
    fn from(order: causal::Order) -> Order {
        match order {
            causal::Order::Before => Order::Before,
            causal::Order::After => Order::After,
            causal::Order::Equal => Order::Equal,
            causal::Order::Concurrent => Order::Concurrent,
            causal::Order::Unknown => Order::Unknown,
        }
    }
}

impl Space {
    /// The causal version of the objects with these ids in this space: of
    /// the changes this copy folded that write one of them, those that no
    /// other of them happened after. A change writes an object when it
    /// creates, updates, deletes or restores it, or holds any operation on
    /// one of its fields. An id this copy holds no change of adds nothing,
    /// so objects with no change give the empty version.
    ///
    /// It covers the objects named, not those they link or reference, and
    /// only the changes this copy holds and can read. A change the copy
    /// holds but cannot read yet, parked because it needs a newer core or
    /// rejected while it waits for its key, counts like one it has not
    /// received, so another copy that reads it can give another version
    /// until this one gets the upgrade or the key. Each call walks
    /// the space's log. A space this copy no longer holds is refused with
    /// `NotFound`.
    pub async fn version(&self, ids: &[ObjectId]) -> Result<Version, Error> {
        let ids = ids.iter().map(|id| id.0).collect();
        let inner = lock(self.inner());
        let (state, log) = held(&inner, self.id())?;
        let mut frames = inner.view.stored_frames();
        let version = causal::version(log, &state.checks, &mut frames, &ids);
        frames.finish().map_err(crate::error::storage)?;
        Ok(Version(version))
    }

    /// How version `a` stands to version `b`, from the changes this copy
    /// holds: two members that hold and can read the same changes answer
    /// the same. A copy that holds one of the changes it needs but cannot
    /// read it yet answers `Unknown` until it folds it; it never answers
    /// otherwise than a copy that folded it.
    /// A version of another space is refused with `InvalidValue`, and a
    /// space this copy no longer holds with `NotFound`.
    pub async fn compare(&self, a: &Version, b: &Version) -> Result<Order, Error> {
        let space = self.id().0;
        for version in [a, b] {
            if version.0.space() != space {
                return Err(Error::new(
                    ErrorCode::InvalidValue,
                    crate::texts::error::version_of_another_space(
                        SpaceId(version.0.space()),
                        self.id(),
                    ),
                ));
            }
        }
        let inner = lock(self.inner());
        let (state, log) = held(&inner, self.id())?;
        let mut frames = inner.view.stored_frames();
        let order = causal::compare(log, &state.checks, &mut frames, &a.0, &b.0)
            .map_err(|_| Error::new(ErrorCode::InvalidValue, crate::texts::error::NOT_AVERSION))?;
        frames.finish().map_err(crate::error::storage)?;
        Ok(order.into())
    }
}

/// The state and the log of `space`, or `NotFound` when the copy does not
/// hold it.
fn held(
    inner: &Inner,
    space: SpaceId,
) -> Result<(&crate::db::SpaceState, &ncdb_core::log::Log), Error> {
    match (inner.spaces.get(&space.0), inner.view.log(space.0)) {
        (Some(state), Some(log)) => Ok((state, log)),
        _ => Err(Error::new(
            ErrorCode::NotFound,
            crate::texts::error::no_such_space(space),
        )),
    }
}
