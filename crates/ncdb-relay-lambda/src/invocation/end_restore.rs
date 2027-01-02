//! The operator's event that ends a restore of the relay (RFC 0007,
//! "Restores and the relay epoch"; NOC-890, named on NOC-1006):
//! [`END_RESTORE_INPUT`](super::END_RESTORE_INPUT), or the same with an
//! `"after"` of 32 hex digits, the space the run before stopped after.
//!
//! A run re-applies the accepted shreds of the spaces after `after` until
//! [`SWEEP_MARGIN`](super::SWEEP_MARGIN) before its deadline, then either
//! names the space it stopped after or, once every space is checked, draws
//! the new epoch. Its end line says which, as `"state":"paused"` with the
//! `"after"` to invoke next, or `"state":"done"` with the new `"epoch"`.

use std::time::Instant;

use ncdb_core::ids::SpaceId;
use ncdb_relay::store::RelayStore;
use ncdb_relay::{EndRestore, Relay};
use serde_json::Value;

use super::SWEEP_MARGIN;

/// The operator's event's value of `"ncdb-relay"`.
pub(super) const NAME: &str = "end-restore";

/// Reads an end-restore event: `Some(after)` for `{"ncdb-relay":
/// "end-restore"}` with at most an `"after"` of 32 hex digits, `None` for
/// anything else.
pub(super) fn read(payload: &Value) -> Option<Option<SpaceId>> {
    let fields = payload.as_object()?;
    if fields.get("ncdb-relay")?.as_str()? != NAME {
        return None;
    }
    match (fields.len(), fields.get("after")) {
        (1, None) => Some(None),
        (2, Some(after)) => Some(Some(space(after.as_str()?)?)),
        _ => None,
    }
}

/// A space id written as 32 hex digits.
fn space(hex: &str) -> Option<SpaceId> {
    if hex.len() != 32 || !hex.is_ascii() {
        return None;
    }
    let mut id = [0u8; 16];
    for (i, byte) in id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(SpaceId(id))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// One run, with its two log lines; whether it failed.
pub(super) async fn run<S: RelayStore>(
    relay: &Relay<S>,
    after: Option<SpaceId>,
    now: u64,
    deadline: Instant,
    log: &(dyn Fn(&str) + Sync),
) -> bool {
    let started = Instant::now();
    let from = after.map_or(String::new(), |space| {
        format!(",\"after\":\"{}\"", hex(&space.0))
    });
    log(&format!(
        "{{\"restore\":\"end\",\"phase\":\"start\"{from},\"at\":{now}}}"
    ));
    let stop = deadline.checked_sub(SWEEP_MARGIN).unwrap_or(deadline);
    let result = relay.end_restore(after, || Instant::now() < stop).await;
    let ms = started.elapsed().as_millis();
    // An error names no table or key; the line keeps only that it failed.
    let (detail, failed) = match result {
        Ok(EndRestore::Paused {
            after,
            spaces,
            deleted,
        }) => (
            format!(
                "\"spaces\":{spaces},\"deleted\":{deleted},\"state\":\"paused\",\"after\":\"{}\"",
                hex(&after.0)
            ),
            false,
        ),
        Ok(EndRestore::Done {
            epoch,
            spaces,
            deleted,
        }) => (
            format!(
                "\"spaces\":{spaces},\"deleted\":{deleted},\"state\":\"done\",\"epoch\":\"{}\"",
                hex(&epoch.0)
            ),
            false,
        ),
        Err(_) => (String::from("\"failed\":true"), true),
    };
    log(&format!(
        "{{\"restore\":\"end\",\"phase\":\"end\",{detail},\"at\":{now},\"ms\":{ms}}}"
    ));
    failed
}
