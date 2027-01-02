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
//! So that an ordinary open reads no log, `meta` records how far this was
//! done for each model: under `known_log_` and the model's hash, the
//! highest local position of `log` the last open with checks and that
//! model looked at. An open looks only at the changes after it; with a
//! model that has no such key, as in a view from before NOC-1122, at every
//! change, so a database an older handle hurt heals on its first open by
//! this core. One key per model keeps two programs with different locks,
//! which open the database in turn, from looking at every change each
//! time.

use std::collections::BTreeMap;

use rusqlite::{Connection, params};

use super::migrate::{fold_parked, unknown};
use super::model::Model;
use super::schema::{hex, meta};
use super::{Error, log_table};
use crate::ids::SpaceId;
use crate::log::Log;
use crate::receive::Checks;

/// The `meta` key of the highest local position an open with `model`
/// looked at.
fn key(model: &Model) -> String {
    format!("known_log_{}", hex(&model.hash()))
}

/// Folds the operations parked as unknown in the changes after the
/// position `meta` records for `model`, or in every change when it
/// records none, and records how far it looked. Without `checks`, it
/// changes nothing, so that an open with checks looks later.
pub(super) fn run<C: Checks>(
    conn: &Connection,
    model: &Model,
    load: impl FnOnce() -> Result<BTreeMap<SpaceId, Log>, Error>,
    checks: Option<impl FnMut(SpaceId) -> C>,
) -> Result<(), Error> {
    if checks.is_none() {
        return Ok(());
    }
    let highest: i64 = conn.query_row(
        "SELECT coalesce(max(local_position), 0) FROM log",
        [],
        |row| row.get(0),
    )?;
    let key = key(model);
    let after = meta(conn, &key)?
        .and_then(|text| text.parse().ok())
        .unwrap_or(0);
    let waiting = log_table::parked_unknown_after(conn, after)?;
    if !waiting.is_empty() {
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
    }
    // Written only when it moved: a write moves `data_version`, and every
    // other handle of the database would read its logs again (NOC-1080).
    if after == highest {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT DO UPDATE SET value = excluded.value",
        params![key, highest.to_string()],
    )?;
    Ok(())
}
