//! The causal version of objects (RFC 0009, "The causal version of
//! objects"; NOC-762, NOC-815, NOC-827).
//!
//! The version of objects of a space is, of the folded changes of the
//! space's log that write one of them, those that no other of them
//! happened after, in RFC 0002's causal order. A change writes an object
//! when it holds any operation on it, folded or parked on its own. Its
//! text is `v1.` and unpadded base64url of the space id and these change
//! ids, sorted by their bytes, so the same read changes give the same
//! text on every member.
//!
//! The member computes it from the dependencies it holds: nothing changes
//! in the change format, the log or what the relay sees. Each call walks
//! the folded changes, as [`crate::moves::later_edits`] does; the log
//! keeps no index of the changes per object yet.
//!
//! A change the log holds but did not fold, parked whole or rejected,
//! cannot be read here, so it counts like a change the copy has not
//! received (RFC 0009; Carsten, 2026-12-09, NOC-845): it counts for
//! nothing in a version, and a walk cannot pass it. Which objects it
//! writes lies in its encrypted content, so the copy cannot know them,
//! and two copies of the same changes can give different texts until
//! this one gets the upgrade or the key. A comparison that names such a
//! change, or needs to walk past one before it can tell, answers
//! [`Order::Unknown`], as for a change the copy does not hold. Such a
//! copy can name, in a version, a change that another named change
//! follows through the unread one, so a comparison answers only when
//! both directions are settled; it never answers wrong, and answers once
//! the copy folds the change.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use data_encoding::BASE64URL_NOPAD;

use crate::ids::{ChangeId, ObjectId, SpaceId};
use crate::log::{Frames, Log};
use crate::membership::ControlBody;
use crate::receive::Checks;

/// What the text of a version starts with.
const PREFIX: &str = "v1.";

/// The causal version of objects of one space.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Version {
    space: SpaceId,
    changes: BTreeSet<ChangeId>,
}

impl Version {
    /// The space whose objects the version is of.
    pub fn space(&self) -> SpaceId {
        self.space
    }

    /// The latest changes that write the objects, sorted by their bytes.
    pub fn changes(&self) -> &BTreeSet<ChangeId> {
        &self.changes
    }
}

/// How one version stands to another (RFC 0009, "The causal version of
/// objects").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Order {
    /// The other version holds changes this one misses.
    Before,
    /// This version holds changes the other misses.
    After,
    /// Both name the same changes.
    Equal,
    /// Each names a change the other neither names nor follows.
    Concurrent,
    /// This copy cannot tell: it does not hold a change one of them names,
    /// or the walk between them needs a dependency it does not hold.
    Unknown,
}

/// Why a comparison is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A version names another space than the log's.
    AnotherSpace,
}

/// Why a text is no version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// It does not start with `v1.`.
    Prefix,
    /// The rest is not unpadded base64url in its one canonical form.
    Encoding,
    /// The bytes are not a space id and whole change ids.
    Length,
    /// The change ids are not sorted by their bytes, or one repeats.
    Order,
}

/// The version of the objects `ids` in `log`'s space. `checks` opens the
/// folded changes, which `frames` gives when the log released them; a
/// change that no longer opens counts for nothing. An id that no folded
/// change writes adds nothing.
pub fn version(
    log: &Log,
    checks: &impl Checks,
    frames: &mut impl Frames,
    ids: &BTreeSet<ObjectId>,
) -> Version {
    let mut writing = BTreeSet::new();
    for (id, _) in log.folded_sealed() {
        let Some(change) = log.change(id, frames) else {
            continue;
        };
        let Ok(payload) = checks.open_folded(&change) else {
            continue;
        };
        if payload.operations.iter().any(|o| ids.contains(&o.object)) {
            writing.insert(id);
        }
    }
    let dependencies = held(log, checks, frames);
    let mut below = BTreeSet::new();
    for id in &writing {
        for dependency in dependencies.get(id).into_iter().flatten() {
            walk(*dependency, &dependencies, &mut below);
        }
    }
    Version {
        space: log.space(),
        changes: writing.difference(&below).copied().collect(),
    }
}

/// Adds `start` and every change its dependencies reach among those held
/// to `past`, stopping where `past` holds a change already.
fn walk(
    start: ChangeId,
    dependencies: &BTreeMap<ChangeId, BTreeSet<ChangeId>>,
    past: &mut BTreeSet<ChangeId>,
) {
    let mut next = vec![start];
    while let Some(id) = next.pop() {
        if past.insert(id) {
            next.extend(dependencies.get(&id).into_iter().flatten().copied());
        }
    }
}

/// The dependencies of each folded sealed change of `log`, and of each
/// control change it holds whose body decodes: a control change's
/// dependencies are readable, whatever its state, and a walk follows them
/// as it follows a sealed change's. A control change whose body does not
/// decode is left out, so a walk that reaches it cannot pass it.
fn held(
    log: &Log,
    checks: &impl Checks,
    frames: &mut impl Frames,
) -> BTreeMap<ChangeId, BTreeSet<ChangeId>> {
    let mut dependencies: BTreeMap<ChangeId, BTreeSet<ChangeId>> = log
        .controls()
        .filter_map(|(change, _)| {
            let body = ControlBody::decode(&change.header().payload).ok()?;
            Some((change.id(), body.dependencies))
        })
        .collect();
    for (id, _) in log.folded_sealed() {
        let Some(change) = log.change(id, frames) else {
            continue;
        };
        if let Ok(payload) = checks.open_folded(&change) {
            dependencies.insert(id, payload.dependencies);
        }
    }
    dependencies
}

/// How `a` stands to `b`, from what `log` holds. `checks` and `frames` are
/// as for [`version`]. Refused when either names another space than the
/// log's.
pub fn compare(
    log: &Log,
    checks: &impl Checks,
    frames: &mut impl Frames,
    a: &Version,
    b: &Version,
) -> Result<Order, Refused> {
    if a.space != log.space() || b.space != log.space() {
        return Err(Refused::AnotherSpace);
    }
    let dependencies = held(log, checks, frames);
    if a.changes == b.changes {
        // Equal texts are equal versions, unless one of their changes is
        // held here but not folded: then this copy cannot tell.
        let unread =
            |id: &ChangeId| log.position_of(*id).is_some() && !dependencies.contains_key(id);
        return Ok(if a.changes.iter().any(unread) {
            Order::Unknown
        } else {
            Order::Equal
        });
    }
    if a.changes
        .iter()
        .chain(&b.changes)
        .any(|id| !dependencies.contains_key(id))
    {
        return Ok(Order::Unknown);
    }
    let a_in_b = within(&a.changes, &b.changes, &dependencies);
    let b_in_a = within(&b.changes, &a.changes, &dependencies);
    // Each direction must be settled: a version of a copy that holds a
    // change parked or rejected may name a change that another of its
    // changes follows through that change, so one direction alone
    // settles nothing.
    Ok(match (a_in_b, b_in_a) {
        (Some(true), Some(true)) => Order::Equal,
        (Some(true), Some(false)) => Order::Before,
        (Some(false), Some(true)) => Order::After,
        (Some(false), Some(false)) => Order::Concurrent,
        _ => Order::Unknown,
    })
}

/// Whether every change of `inner` is one of `outer` or happened before
/// one of them: `None` when the walk back from `outer` reached, before it
/// found them all, a dependency the copy does not hold, or holds parked or
/// rejected, which it cannot walk past.
fn within(
    inner: &BTreeSet<ChangeId>,
    outer: &BTreeSet<ChangeId>,
    dependencies: &BTreeMap<ChangeId, BTreeSet<ChangeId>>,
) -> Option<bool> {
    let mut missing: BTreeSet<ChangeId> = inner.difference(outer).copied().collect();
    let mut past = BTreeSet::new();
    let mut next: Vec<ChangeId> = outer.iter().copied().collect();
    let mut gap = false;
    while let Some(id) = next.pop() {
        if missing.is_empty() {
            return Some(true);
        }
        if !past.insert(id) {
            continue;
        }
        missing.remove(&id);
        match dependencies.get(&id) {
            Some(deps) => next.extend(deps.iter().copied()),
            None => gap = true,
        }
    }
    if missing.is_empty() {
        Some(true)
    } else if gap {
        None
    } else {
        Some(false)
    }
}

/// `v1.` and unpadded base64url of the space id and the change ids.
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut bytes = self.space.0.to_vec();
        for id in &self.changes {
            bytes.extend_from_slice(&id.0);
        }
        write!(f, "{PREFIX}{}", BASE64URL_NOPAD.encode(&bytes))
    }
}

/// Prints the text: a version names ids, never content.
impl fmt::Debug for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Version({self})")
    }
}

/// Reads a version's text in its one canonical form: the prefix, strict
/// unpadded base64url, a space id and change ids sorted by their bytes,
/// none twice.
impl FromStr for Version {
    type Err = ReadError;

    fn from_str(text: &str) -> Result<Version, ReadError> {
        let body = text.strip_prefix(PREFIX).ok_or(ReadError::Prefix)?;
        let bytes = BASE64URL_NOPAD
            .decode(body.as_bytes())
            .map_err(|_| ReadError::Encoding)?;
        if bytes.len() < 16 || (bytes.len() - 16) % 32 != 0 {
            return Err(ReadError::Length);
        }
        let (space, rest) = bytes.split_at(16);
        let mut changes = BTreeSet::new();
        let mut last: Option<ChangeId> = None;
        for chunk in rest.chunks(32) {
            let id = ChangeId(chunk.try_into().map_err(|_| ReadError::Length)?);
            if last.is_some_and(|l| l >= id) {
                return Err(ReadError::Order);
            }
            last = Some(id);
            changes.insert(id);
        }
        Ok(Version {
            space: SpaceId(space.try_into().map_err(|_| ReadError::Length)?),
            changes,
        })
    }
}
