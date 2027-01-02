//! The SQLite backend's paged reads of `person_keys`: one page of a
//! space's records in id order (RFC 0007, "Pages of person-key records";
//! NOC-1025), and the spaces that hold records in space id order, which a
//! restore re-applies the shreds of (RFC 0007, "Restores and the relay
//! epoch"; NOC-890). Both page with `>` on a blob key: an id is 16 bytes,
//! and SQLite orders blobs byte by byte, so an empty blob sorts before
//! every id.

use ncdb_core::ids::SpaceId;
use rusqlite::{Connection, params};

use super::{array, failed, record_columns, stored_record};
use crate::store::{PersonKeyId, PersonKeyRecord, StoreError};

/// At most `limit` records of `space` after `after`, in id order.
pub(super) fn after(
    connection: &Connection,
    space: SpaceId,
    after: Option<PersonKeyId>,
    limit: u32,
) -> Result<Vec<PersonKeyRecord>, StoreError> {
    let after = after.map_or_else(Vec::new, |id| id.0.to_vec());
    let mut statement = connection
        .prepare(
            "SELECT id, generation, writer, wrapped, signature FROM person_keys
             WHERE space = ?1 AND id > ?2 ORDER BY id LIMIT ?3",
        )
        .map_err(failed("person keys"))?;
    let rows = statement
        .query_map(params![space.0, after, limit], record_columns)
        .map_err(failed("person keys"))?;
    let mut records = Vec::new();
    for row in rows {
        records.push(stored_record(row.map_err(failed("person keys"))?)?);
    }
    Ok(records)
}

/// At most `limit` spaces after `after` that hold a record, in id order.
pub(super) fn spaces(
    connection: &Connection,
    after: Option<SpaceId>,
    limit: u32,
) -> Result<Vec<SpaceId>, StoreError> {
    let after = after.map_or_else(Vec::new, |space| space.0.to_vec());
    let mut statement = connection
        .prepare(
            "SELECT DISTINCT space FROM person_keys WHERE space > ?1
             ORDER BY space LIMIT ?2",
        )
        .map_err(failed("person-key spaces"))?;
    let rows = statement
        .query_map(params![after, limit], |row| row.get::<_, Vec<u8>>(0))
        .map_err(failed("person-key spaces"))?;
    let mut spaces = Vec::new();
    for row in rows {
        spaces.push(SpaceId(array(row.map_err(failed("person-key spaces"))?)?));
    }
    Ok(spaces)
}
