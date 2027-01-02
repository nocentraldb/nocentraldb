//! What a view gains when a core that has lifted the rule for authors of
//! another account opens it (RFC 0013, "When the rule is lifted"): the
//! rich-text updates parked for their author's account fold, each field
//! again in stamp order, as RFC 0004 folds a parked operation after an
//! upgrade. The state is a function of the set of operations, so the view
//! ends as it would had it folded them on arrival.
//!
//! It runs on every open with checks, and opens a change only when the
//! checks no longer park it: with the rule in force, nothing is opened.
//! It reads the logs only when an operation is parked for its author's
//! account (NOC-693).

use std::collections::BTreeMap;

use rusqlite::Connection;

use super::Error;
use super::migrate::fold_parked;
use super::model::Model;
use crate::ids::SpaceId;
use crate::log::{Log, OperationParkReason};
use crate::receive::Checks;

/// Folds the updates parked for their author's account in every space
/// whose checks no longer park them.
pub(super) fn run<C: Checks>(
    conn: &Connection,
    model: &Model,
    load: impl FnOnce() -> Result<BTreeMap<SpaceId, Log>, Error>,
    mut checks: Option<impl FnMut(SpaceId) -> C>,
) -> Result<(), Error> {
    let Some(factory) = checks.as_mut() else {
        return Ok(());
    };
    if !super::log_table::parks_any(conn, OperationParkReason::RichTextOtherAccount)? {
        return Ok(());
    }
    let logs = load()?;
    let mut lifted = BTreeMap::new();
    for (space, log) in logs {
        let parked: Vec<_> = log
            .folded_sealed()
            .into_iter()
            .filter(|(_, parked)| parked.iter().any(|p| for_account(p.reason)))
            .collect();
        if parked.is_empty() {
            continue;
        }
        let mut space_checks = factory(space);
        let controls: Vec<_> = log.folded_controls().cloned().collect();
        space_checks.add_controls(&controls);
        let lifts = parked.iter().any(|(id, _)| {
            log.fields(*id)
                .is_some_and(|fields| !space_checks.other_account(&fields))
        });
        if lifts {
            lifted.insert(space, log);
        }
    }
    if lifted.is_empty() {
        return Ok(());
    }
    fold_parked(conn, model, &mut lifted, checks, for_account, true, None)
}

/// Whether an operation was parked for its author's account.
fn for_account(reason: OperationParkReason) -> bool {
    reason == OperationParkReason::RichTextOtherAccount
}
