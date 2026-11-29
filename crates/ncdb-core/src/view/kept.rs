//! The rich-text fields the view keeps decoded between folds (NOC-646 A):
//! each with its state and the Yrs document the state's last fold loaded.
//! A field's next fold takes its state from here instead of decoding the
//! bytes of `fs_<collection>`, and the receive that folded it writes the
//! state's bytes once, when its transaction ends. The bytes are those the
//! fold writes without this: the state is the same value, and the
//! document holds the items its bytes hold.
//!
//! What the view keeps must never differ from what its tables hold once a
//! transaction ends. So it is dropped when a receive fails, as its
//! transaction rolls back; when the view's person keys change; when a
//! rebuild steps; and before a receive whenever the database changed since
//! the last receive committed, by this connection or another, since only a
//! receive keeps it up to date. Within a receive, an un-fold or a refold
//! that clears a field's state drops what is kept of it first. Only the
//! fold of a receive into the view's own tables keeps fields; a rebuild's
//! staging tables, a migration and a refold at open fold as before.

// Without rich text the view keeps no field: only the rich-text fold
// takes and puts them.
#![cfg_attr(not(ncdb_rich_text), allow(dead_code))]

use std::collections::BTreeMap;

use rusqlite::{Connection, params};

use super::Error;
use super::schema::states;
use crate::ids::{ObjectId, SpaceId};

/// The most fields the view keeps. A kept field holds about 3.2 MB at
/// 10,000 operations and 32 MB at 100,000, where its stored bytes are
/// 1.2 MB and 12 MB; a first sync folds one document after another, and
/// typing changes one field at a time.
pub(super) const MOST: usize = 2;

/// A kept field: its space, its collection by the view's name, its object
/// and its name.
pub(super) type Field = (SpaceId, String, ObjectId, String);

/// What the view keeps of a field.
#[cfg(ncdb_rich_text)]
pub(super) type Held = crate::rich_text::State;
#[cfg(not(ncdb_rich_text))]
pub(super) type Held = std::convert::Infallible;

struct Entry {
    held: Held,
    /// Whether `fs_<collection>` holds older bytes than `held`.
    unwritten: bool,
    /// When a fold last took it, for dropping the field used longest ago.
    used: u64,
}

/// The fields the view keeps, and what the database was when it last
/// wrote them.
#[derive(Default)]
pub(super) struct Kept {
    entries: BTreeMap<Field, Entry>,
    uses: u64,
    /// The connection's count of changed rows and SQLite's data version
    /// after the last receive committed.
    written: Option<(u64, i64)>,
}

impl Kept {
    /// Drops every field.
    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.written = None;
    }

    /// Before a receive: drops every field unless the database is as the
    /// last receive left it.
    pub(super) fn check(&mut self, conn: &Connection) -> Result<(), Error> {
        if self.written != Some(marks(conn)?) {
            self.clear();
        }
        Ok(())
    }

    /// After a receive committed: what the database is now.
    pub(super) fn committed(&mut self, conn: &Connection) -> Result<(), Error> {
        self.written = Some(marks(conn)?);
        Ok(())
    }

    /// Takes a field's state out, and whether its bytes are still to be
    /// written. The fold puts it back with [`Kept::put`].
    pub(super) fn take(&mut self, field: &Field) -> Option<(Held, bool)> {
        self.entries
            .remove(field)
            .map(|entry| (entry.held, entry.unwritten))
    }

    /// Keeps a field's state; gives back the field used longest ago when
    /// the view keeps too many, with its state if its bytes are still to be
    /// written.
    pub(super) fn put(
        &mut self,
        field: Field,
        held: Held,
        unwritten: bool,
    ) -> Option<(Field, Held)> {
        self.uses += 1;
        let used = self.uses;
        self.entries.insert(
            field,
            Entry {
                held,
                unwritten,
                used,
            },
        );
        if self.entries.len() <= MOST {
            return None;
        }
        let oldest = self
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.used)
            .map(|(field, _)| field.clone())?;
        let entry = self.entries.remove(&oldest)?;
        entry.unwritten.then_some((oldest, entry.held))
    }

    /// Drops what is kept of one field of `object`, or of all its fields
    /// when `field` is `None`: its state in the table is cleared.
    pub(super) fn forget(&mut self, space: SpaceId, object: ObjectId, field: Option<&str>) {
        self.entries.retain(|(s, _, o, f), _| {
            !(*s == space && *o == object && field.is_none_or(|field| field == f))
        });
    }

    /// Writes the bytes of every field whose bytes are still to be written;
    /// gives how many it wrote.
    pub(super) fn write_all(&mut self, conn: &Connection) -> Result<usize, Error> {
        let mut written = 0;
        for (field, entry) in &mut self.entries {
            if entry.unwritten {
                write(conn, field, &entry.held)?;
                entry.unwritten = false;
                written += 1;
            }
        }
        Ok(written)
    }
}

/// Writes a kept field's state into `fs_<collection>`.
pub(super) fn write(conn: &Connection, field: &Field, held: &Held) -> Result<(), Error> {
    let (space, collection, object, name) = field;
    conn.prepare(&format!(
        "INSERT INTO {} (space_id, object_id, field, state) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT DO UPDATE SET state = excluded.state",
        states(collection)
    ))?
    .execute(params![space.0, object.0, name, bytes(held)])?;
    Ok(())
}

#[cfg(ncdb_rich_text)]
fn bytes(held: &Held) -> Vec<u8> {
    held.bytes()
}

#[cfg(not(ncdb_rich_text))]
fn bytes(held: &Held) -> Vec<u8> {
    match *held {}
}

/// The connection's count of changed rows and SQLite's data version, which
/// changes when another connection commits.
fn marks(conn: &Connection) -> Result<(u64, i64), Error> {
    let version = conn.query_row("PRAGMA data_version", [], |r| r.get(0))?;
    Ok((conn.total_changes(), version))
}
