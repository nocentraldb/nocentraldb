//! The tables of the SQLite backend: the log, with an index of its control
//! entries alone (NOC-660), and the spaces' heads, the
//! membership table, the person-key store, the one space of each account
//! the relay does not list, the highest statement number per identity, uploads and download tokens,
//! the pairing mailbox's records, requests and waits (RFC 0019) with the
//! challenges of its requests, and the epoch. A relay whose database was
//! made before a table existed gains it, empty, the next time it opens.
//!
//! The spaces' file stores (RFC 0007, "Stored files"; NOC-852): `files`
//! holds each committed file of a space, `file_uploads` each upload in
//! parts not committed yet, with its parts' hashes, `file_parts` the bytes
//! of each part of both and when each arrived, `file_tokens` the part and file URLs the server
//! serves (a part URL names its part, a file URL none), and `file_usage`
//! the stored bytes of the spaces each identity created; `spaces` counts
//! each space's own.
//!
//! [`migrate`] brings a database an older relay wrote up to this schema:
//! `admissions` gains `file_bytes`, the file limit of an admission of
//! version 2 (RFC 0015, "Stored file bytes"), null in every row it held,
//! and `spaces` gains `file_bytes`, 0 in every row.

use rusqlite::Connection;

/// Adds the columns this schema has and an older database lacks. Runs in
/// the transaction that creates the tables, after [`SCHEMA`].
pub(super) fn migrate(connection: &Connection) -> rusqlite::Result<()> {
    if !has_column(connection, "admissions", "file_bytes")? {
        connection.execute_batch("ALTER TABLE admissions ADD COLUMN file_bytes INTEGER")?;
    }
    if !has_column(connection, "spaces", "file_bytes")? {
        connection
            .execute_batch("ALTER TABLE spaces ADD COLUMN file_bytes INTEGER NOT NULL DEFAULT 0")?;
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
    head INTEGER NOT NULL,
    file_bytes INTEGER NOT NULL DEFAULT 0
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
CREATE TABLE IF NOT EXISTS files (
    space BLOB NOT NULL,
    id BLOB NOT NULL,
    size INTEGER NOT NULL,
    uploader BLOB NOT NULL,
    committed_at INTEGER NOT NULL,
    PRIMARY KEY (space, id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS file_uploads (
    space BLOB NOT NULL,
    id BLOB NOT NULL,
    member BLOB NOT NULL,
    size INTEGER NOT NULL,
    hashes BLOB NOT NULL,
    began_at INTEGER NOT NULL,
    PRIMARY KEY (space, id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS file_uploads_began ON file_uploads (began_at);
CREATE TABLE IF NOT EXISTS file_parts (
    space BLOB NOT NULL,
    id BLOB NOT NULL,
    n INTEGER NOT NULL,
    hash BLOB NOT NULL,
    at INTEGER NOT NULL,
    bytes BLOB NOT NULL,
    UNIQUE (space, id, n)
);
CREATE TABLE IF NOT EXISTS file_tokens (
    token BLOB PRIMARY KEY,
    space BLOB NOT NULL,
    id BLOB NOT NULL,
    n INTEGER,
    expires_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS file_tokens_expiry ON file_tokens (expires_at);
CREATE TABLE IF NOT EXISTS file_usage (
    identity BLOB PRIMARY KEY,
    bytes INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS pairing_challenges (
    id BLOB PRIMARY KEY,
    first INTEGER NOT NULL,
    second INTEGER NOT NULL,
    member BLOB NOT NULL
) WITHOUT ROWID;
";
