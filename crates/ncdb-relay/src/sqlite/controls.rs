//! The SQLite backend's reads of a space's control entries (RFC 0007,
//! "Keys and the person-key store"): the log's rows of kind control, in
//! position order.

use ncdb_core::change::Kind;
use ncdb_core::ids::SpaceId;
use rusqlite::{Connection, params};

use super::{entries, int};
use crate::store::{Entry, Position, StoreError};

const READ: &str = "SELECT position, change, accepted_at, author, kind, frame FROM log
     WHERE space = ?1 AND position > ?2 AND kind = ?3 ORDER BY position LIMIT ?4";

const READ_UNTIL: &str = "SELECT position, change, accepted_at, author, kind, frame FROM log
     WHERE space = ?1 AND position > ?2 AND position <= ?3 AND kind = ?4
     ORDER BY position LIMIT ?5";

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
        READ,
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
        READ_UNTIL,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlite::SqliteStore;

    /// What SQLite's planner says it does for `sql` with `values` bound.
    fn plan(store: &SqliteStore, sql: &str, values: impl rusqlite::Params) -> String {
        let connection = store.connection();
        let mut statement = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .expect("the query prepares");
        let details: Vec<String> = statement
            .query_map(values, |row| row.get::<_, String>(3))
            .expect("the plan")
            .map(|detail| detail.expect("a step of the plan"))
            .collect();
        details.join("; ")
    }

    #[test]
    fn reading_control_entries_searches_the_control_only_index() {
        // NOC-660: `keys` reads a space's control entries without walking
        // its sealed rows.
        let store = SqliteStore::in_memory().expect("a database");
        let space = [7u8; 16];
        let read = plan(&store, READ, params![space, 0, 1, 64]);
        let until = plan(&store, READ_UNTIL, params![space, 0, 10_000, 1, 64]);
        assert!(read.contains("USING INDEX log_controls"), "{read}");
        assert!(until.contains("USING INDEX log_controls"), "{until}");
    }
}
