//! Where every write transaction of the view begins, and how the view's
//! connection is set up.

use rusqlite::{Connection, Savepoint};

/// Sets up `conn` for the view: WAL mode, `synchronous = FULL` and
/// `secure_delete` on (RFC 0006, "Desktop and mobile" and "What the view
/// stores in plaintext").
pub(super) fn prepare(conn: &Connection) -> rusqlite::Result<()> {
    // journal_mode answers with the mode it set, so it is a query.
    conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
    conn.execute_batch("PRAGMA synchronous = FULL; PRAGMA secure_delete = ON;")?;
    // A checkpoint folds the write-ahead log back at about 4 MiB (1,000
    // pages); after one, the file shrinks to that size again, instead of
    // keeping the size a burst grew it to until the database closes
    // (NOC-422). Where a browser keeps a rollback journal, it does not
    // apply.
    conn.execute_batch("PRAGMA journal_size_limit = 4194304;")
}

/// Begins a write transaction on `conn`; inside one already, a savepoint
/// of it, which rolls back alone.
pub(super) fn begin(conn: &mut Connection) -> rusqlite::Result<Savepoint<'_>> {
    conn.savepoint()
}

