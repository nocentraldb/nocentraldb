//! The tables of the SQLite backend: the log, with an index of its control
//! entries alone (NOC-660), and the spaces' heads, the
//! membership table, the person-key store, the one space of each account
//! the relay does not list, the highest statement number per identity, uploads and download tokens,
//! the pairing mailbox's records, requests and waits (RFC 0019), and the
//! epoch.
//!
//! [`migrate`] brings a database an older relay wrote up to this schema:
//! `admissions` gains `file_bytes`, the file limit of an admission of
//! version 2 (RFC 0015, "Stored file bytes"; NOC-852), null in every row
//! it held.

use rusqlite::Connection;

/// Adds the columns this schema has and an older database lacks. Runs in
/// the transaction that creates the tables, after [`SCHEMA`].
pub(super) fn migrate(connection: &Connection) -> rusqlite::Result<()> {
    if !has_column(connection, "admissions", "file_bytes")? {
        connection.execute_batch("ALTER TABLE admissions ADD COLUMN file_bytes INTEGER")?;
    }
    Ok(())
}

fn has_column(connection: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    let mut statement = connection.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let names = statement.query_map([table], |row| row.get::<_, String>(0))?;
    for name in names {
        if name? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS relay (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    epoch BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS spaces (
    id BLOB PRIMARY KEY,
    head INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS log (
    space BLOB NOT NULL,
    position INTEGER NOT NULL,
    change BLOB NOT NULL,
    accepted_at INTEGER NOT NULL,
    author BLOB NOT NULL,
    kind INTEGER NOT NULL,
    frame BLOB NOT NULL,
    PRIMARY KEY (space, position)
) WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS log_change ON log (space, change);
CREATE INDEX IF NOT EXISTS log_controls ON log (space, position) WHERE kind = 1;
CREATE TABLE IF NOT EXISTS members (
    space BLOB NOT NULL,
    member BLOB NOT NULL,
    current INTEGER NOT NULL,
    state BLOB NOT NULL,
    PRIMARY KEY (space, member)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS members_current ON members (member, space) WHERE current = 1;
CREATE TABLE IF NOT EXISTS person_keys (
    space BLOB NOT NULL,
    id BLOB NOT NULL,
    generation INTEGER NOT NULL,
    writer BLOB NOT NULL,
    wrapped BLOB NOT NULL,
    signature BLOB NOT NULL,
    PRIMARY KEY (space, id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS uploads (
    token BLOB PRIMARY KEY,
    id BLOB NOT NULL UNIQUE,
    space BLOB NOT NULL,
    member BLOB NOT NULL,
    size INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    frame BLOB
);
CREATE INDEX IF NOT EXISTS uploads_expiry ON uploads (expires_at);
CREATE TABLE IF NOT EXISTS guest_spaces (
    account BLOB PRIMARY KEY,
    space BLOB NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS admissions (
    identity BLOB PRIMARY KEY,
    until INTEGER NOT NULL,
    spaces INTEGER NOT NULL,
    key BLOB NOT NULL,
    created INTEGER NOT NULL,
    file_bytes INTEGER
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS statements (
    identity BLOB PRIMARY KEY,
    number INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS downloads (
    token BLOB PRIMARY KEY,
    space BLOB NOT NULL,
    position INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS downloads_expiry ON downloads (expires_at);
CREATE TABLE IF NOT EXISTS mailbox_records (
    identity BLOB PRIMARY KEY,
    number INTEGER NOT NULL,
    record BLOB NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS pairings (
    id BLOB PRIMARY KEY,
    identity BLOB NOT NULL,
    member BLOB NOT NULL,
    posted_at INTEGER NOT NULL,
    until INTEGER NOT NULL,
    wait INTEGER NOT NULL,
    sealed BLOB,
    state INTEGER NOT NULL,
    answer BLOB
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS pairings_identity ON pairings (identity, posted_at);
CREATE INDEX IF NOT EXISTS pairings_member ON pairings (member);
CREATE INDEX IF NOT EXISTS pairings_until ON pairings (until);
";
