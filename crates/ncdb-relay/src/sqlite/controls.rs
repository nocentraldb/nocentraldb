//! The SQLite backend's reads of a space's control entries (RFC 0007,
//! "Keys and the person-key store"): the log's rows of kind control, in
//! position order, through the partial index `log_controls`, so that a read
//! visits the control rows alone and none of the sealed rows between them
//! (NOC-660). A database written before the index gains it when a relay
//! opens it, in one pass over the log.
//!
//! The index is part of the same database as the log and is read in the
//! same transaction, so it holds every control change the log holds. It
//! needs no control number of its own, which the AWS backend keeps because
//! DynamoDB reads a global secondary index only eventually consistent
//! (NOC-833 Q1; RFC 0007, "Joining a space").
//!
//! SQLite uses a partial index only for a query whose `WHERE` implies the
//! index's own, which a bound parameter cannot: the kind is written into
//! the query as the literal 1, [`Kind::CONTROL`]. Both queries name the
//! index with `INDEXED BY`: the primary key covers the same range of
//! positions, and SQLite's planner, without statistics, prefers it.

use ncdb_core::change::Kind;
use ncdb_core::ids::SpaceId;
use rusqlite::{Connection, params};

use super::{entries, int};
use crate::store::{Entry, Position, StoreError};

const READ: &str =
    "SELECT position, change, accepted_at, author, kind, frame FROM log INDEXED BY log_controls
     WHERE space = ?1 AND position > ?2 AND kind = 1 ORDER BY position LIMIT ?3";

const READ_UNTIL: &str =
    "SELECT position, change, accepted_at, author, kind, frame FROM log INDEXED BY log_controls
     WHERE space = ?1 AND position > ?2 AND position <= ?3 AND kind = 1
     ORDER BY position LIMIT ?4";

/// The control entries of `space` after `after`, at most `limit`.
pub(super) fn read(
    connection: &Connection,
    space: SpaceId,
    after: Position,
    limit: u32,
) -> Result<Vec<Entry>, StoreError> {
    entries(
        connection,
        READ,
        params![space.0, int(after), i64::from(limit)],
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
            i64::from(limit)
        ],
    )
}

const _: () = assert!(
    Kind::CONTROL.0 == 1,
    "the queries and the index name the kind 1"
);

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
        let read = plan(&store, READ, params![space, 0, 64]);
        let until = plan(&store, READ_UNTIL, params![space, 0, 10_000, 64]);
        assert!(read.contains("USING INDEX log_controls"), "{read}");
        assert!(until.contains("USING INDEX log_controls"), "{until}");
    }
}
