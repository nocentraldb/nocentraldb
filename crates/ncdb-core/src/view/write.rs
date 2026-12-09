//! Where every write transaction of the view begins, and how the view's
//! connection is set up.
//!
//! Each write transaction begins IMMEDIATE (NOC-892): it takes the write
//! lock when it begins, before it reads. Another connection to the same
//! file, such as a second process that syncs the same database, then
//! waits for it, up to the connection's busy timeout, which rusqlite sets
//! to 5 s when it opens one. Begun DEFERRED, a transaction that read
//! first could not write once the other connection committed in between:
//! SQLite answers that with "database is locked" at once, and calls no
//! busy handler, since the transaction read a snapshot that is stale now.
//!
//! In a browser the view runs one connection (RFC 0006, "SQLite on each
//! target"), so no other connection takes the lock there, and IMMEDIATE
//! changes nothing.

use std::ops::Deref;

use rusqlite::{Connection, Savepoint, Transaction, TransactionBehavior};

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

/// A write transaction, or a savepoint inside one; it rolls back when it
/// drops uncommitted.
pub(super) enum Write<'c> {
    Transaction(Transaction<'c>),
    Savepoint(Savepoint<'c>),
}

impl Write<'_> {
    pub(super) fn commit(self) -> rusqlite::Result<()> {
        match self {
            Write::Transaction(tx) => tx.commit(),
            Write::Savepoint(sp) => sp.commit(),
        }
    }
}

impl Deref for Write<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        match self {
            Write::Transaction(tx) => tx,
            Write::Savepoint(sp) => sp,
        }
    }
}

/// Begins a write transaction on `conn`, IMMEDIATE; inside one already, a
/// savepoint of it, which rolls back alone.
pub(super) fn begin(conn: &mut Connection) -> rusqlite::Result<Write<'_>> {
    if conn.is_autocommit() {
        Transaction::new(conn, TransactionBehavior::Immediate).map(Write::Transaction)
    } else {
        conn.savepoint().map(Write::Savepoint)
    }
}

/// Begins the write transaction of a batch on `conn`, IMMEDIATE, which
/// [`View::end_batch`](super::View::end_batch) commits.
pub(super) fn begin_batch(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("BEGIN IMMEDIATE")
}

/// Begins the write transaction an open runs in, on `conn`, IMMEDIATE,
/// which the open keeps after.
pub(super) fn begin_open(conn: &Connection) -> rusqlite::Result<Transaction<'_>> {
    Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "write_tests.rs"]
mod tests;
