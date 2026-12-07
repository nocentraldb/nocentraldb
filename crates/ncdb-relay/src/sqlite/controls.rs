//! The SQLite backend's reads of a space's control entries (RFC 0007,
//! "Keys and the person-key store"): the log's rows of kind control, in
//! position order.

use ncdb_core::change::Kind;
use ncdb_core::ids::SpaceId;
use rusqlite::{Connection, params};

use super::{entries, int};
use crate::store::{Entry, Position, StoreError};

/// The control entries of `space` after `after`, at most `limit`.
pub(super) fn read(
    connection: &Connection,
    space: SpaceId,
    after: Position,
    limit: u32,
) -> Result<Vec<Entry>, StoreError> {
    // The kind comes before the frame in a row, so SQLite skips a
    // sealed row without reading its frame's overflow pages.
    entries(
        connection,
        "SELECT position, change, accepted_at, author, kind, frame FROM log
         WHERE space = ?1 AND position > ?2 AND kind = ?3 ORDER BY position LIMIT ?4",
        params![space.0, int(after), int(Kind::CONTROL.0), i64::from(limit)],
    )
}

/// The control entries of `space` in `(after, until]`, at most `limit`.
pub(super) fn read_until(
    connection: &Connection,
    space: SpaceId,
    after: Position,
    until: Position,
    limit: u32,
) -> Result<Vec<Entry>, StoreError> {
    entries(
        connection,
        "SELECT position, change, accepted_at, author, kind, frame FROM log
         WHERE space = ?1 AND position > ?2 AND position <= ?3 AND kind = ?4
         ORDER BY position LIMIT ?5",
        params![
            space.0,
            int(after),
            // A bound past every position SQLite stores reads to the end.
            int(until.min(i64::MAX as u64)),
            int(Kind::CONTROL.0),
            i64::from(limit)
        ],
    )
}
