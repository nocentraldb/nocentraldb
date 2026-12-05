//! What a closed database on disk holds of its relay, read without its
//! lock and without its keys (NOC-531): deleting a database reads it
//! first, so that changes that exist only on this device are never
//! deleted without the app asking for it (GENESIS.md, principle 3).

use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension};

use super::Error;

/// What a database holds of its relay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayState {
    /// Whether a relay ever answered the database: it keeps a relay
    /// epoch, or a change of its log has a relay position.
    pub reached: bool,
    /// How many changes of its log have no relay position: the relay has
    /// not confirmed them, or refused them. Every author's changes count,
    /// so the number errs on the safe side after a relay epoch changed.
    pub unconfirmed: u64,
}

/// The relay state of the closed database in the file at `path`, which
/// must exist: nothing is created, and the view's tables are only read.
/// A file this core never wrote to holds no change and reached no relay.
pub fn relay_state_at(path: &Path) -> Result<RelayState, Error> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let table = |name: &str| -> Result<bool, Error> {
        Ok(conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [name],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    };
    let epoch = match table("meta")? {
        true => super::schema::meta(&conn, super::relay::RELAY_EPOCH)?.is_some(),
        false => false,
    };
    let (unconfirmed, positioned): (i64, i64) = match table("log")? {
        true => conn.query_row(
            "SELECT COUNT(*) - COUNT(relay_position), COUNT(relay_position) FROM log",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?,
        false => (0, 0),
    };
    Ok(RelayState {
        reached: epoch || positioned > 0,
        unconfirmed: u64::try_from(unconfirmed).unwrap_or(0),
    })
}
