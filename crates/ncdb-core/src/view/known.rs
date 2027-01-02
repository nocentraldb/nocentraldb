//! What another handle parked as unknown and this open's model knows
//! (NOC-1122; RFC 0009, "What `nc.open` does", step 4: an open "folds
//! parked operations that are now known"). A handle opened with an older
//! lock parks an operation on a field only a newer lock has, as an
//! unknown field, even when a handle with the newer lock has already
//! added the field to the view beside it: the migration that folds such
//! operations ran before the change arrived. The next open with checks
//! folds every such operation its model knows, as a migration does, and
//! leaves parked what it does not know.
//!
//! So that an ordinary open reads no log, `meta` records, for each model,
//! what the last open with checks and that model left parked as unknown:
//! under `known_` and the model's hash, a digest of every such operation,
//! by space, change and position in the change, with its reason. An open
//! that finds the same set has nothing to do. Any other set, and a model
//! with no such key, as in a view from before NOC-1122, it looks at
//! whole, so a database an older handle hurt heals on its first open by
//! this core. A digest of what is parked, and not a position in the log,
//! since a change folded late keeps its old position: one that waited for
//! a key or a membership while this model looked, and parks a field when
//! it folds later, is seen all the same. One key per model keeps two
//! programs with different locks, which open the database in turn, from
//! looking again each time.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

use super::migrate::{fold_parked, unknown};
use super::model::Model;
use super::schema::{hex, meta};
use super::{Error, log_table};
use crate::ids::{ChangeId, SpaceId};
use crate::log::Log;
use crate::receive::Checks;

/// The `meta` key of what an open with `model` left parked as unknown.
fn key(model: &Model) -> String {
    format!("known_{}", hex(&model.hash()))
}

/// A digest of the operations parked as unknown, in the order `parked`
/// gives them.
fn digest(parked: &[log_table::UnknownParked]) -> String {
    let mut hasher = Sha256::new();
    for (space, change, position, reason) in parked {
        hasher.update(space.0);
        hasher.update(change.0);
        hasher.update(position.to_be_bytes());
        hasher.update(reason.as_bytes());
        hasher.update([0]);
    }
    hex(&hasher.finalize())
}

/// Folds the operations parked as unknown, when what is parked differs
/// from what the last open with `model` left, and records what it leaves.
/// Without `checks`, it changes nothing, so that an open with checks
/// looks later.
pub(super) fn run<C: Checks>(
    conn: &Connection,
    model: &Model,
    load: impl FnOnce() -> Result<BTreeMap<SpaceId, Log>, Error>,
    checks: Option<impl FnMut(SpaceId) -> C>,
) -> Result<(), Error> {
    if checks.is_none() {
        return Ok(());
    }
    let key = key(model);
    let recorded = meta(conn, &key)?;
    let parked = log_table::parked_unknown(conn)?;
    let mut now = digest(&parked);
    if recorded.as_deref() == Some(now.as_str()) {
        return Ok(());
    }
    if !parked.is_empty() {
        let waiting: BTreeSet<(SpaceId, ChangeId)> = parked
            .iter()
            .map(|(space, change, _, _)| (*space, *change))
            .collect();
        let mut logs: BTreeMap<SpaceId, Log> = load()?
            .into_iter()
            .filter(|(space, _)| waiting.iter().any(|(s, _)| s == space))
            .collect();
        fold_parked(
            conn,
            model,
            &mut logs,
            checks,
            unknown,
            false,
            Some(&waiting),
        )?;
        // The operations folded now went past Derive.
        super::derive::fill_all(conn, model)?;
        now = digest(&log_table::parked_unknown(conn)?);
    }
    // Written only when it moved: a write moves `data_version`, and every
    // other handle of the database would read its logs again (NOC-1080).
    if recorded.as_deref() == Some(now.as_str()) {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT DO UPDATE SET value = excluded.value",
        params![key, now],
    )?;
    Ok(())
}
