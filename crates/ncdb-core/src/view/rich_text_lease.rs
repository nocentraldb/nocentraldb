//! The device-local table of rich-text client ids (RFC 0013, "Reusing a
//! client id"): for each field of an object, the client ids this member
//! used, the nonce of each, the clock it reached, and whether a writer
//! holds it now. A binding, or a write by an agent, leases one for as long
//! as it writes, so a document collects one client id per device and
//! parallel writer instead of one per editor session, and a member never
//! writes one item id twice.
//!
//! The table `rich_text_clients` lives in the member's SQLite file beside
//! the view, but is no part of it: no fold computes it, so neither folding
//! the log again nor a rebuild touches it. It is made when first used
//! (`CREATE TABLE IF NOT EXISTS`), and a core that does not know it
//! ignores it, so the view format version stays as it is.

use rusqlite::{OptionalExtension, params};

use super::{Error, View};
use crate::ids::{MemberId, ObjectId, SpaceId};
use crate::rich_text::client_id;

/// A client id leased to one writer of one rich-text field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lease {
    /// The space of the object.
    pub space: SpaceId,
    /// The object.
    pub object: ObjectId,
    /// The Yjs client id, derived from the member and the nonce.
    pub client: u64,
    /// The nonce an operation 5 lists for the client id.
    pub nonce: [u8; 8],
    /// The clock the client id reached when it was last released.
    pub clock: u64,
}

const TABLE: &str = "CREATE TABLE IF NOT EXISTS rich_text_clients (
    space_id BLOB NOT NULL,
    object_id BLOB NOT NULL,
    collection TEXT NOT NULL,
    field TEXT NOT NULL,
    client_id INTEGER NOT NULL,
    nonce BLOB NOT NULL,
    clock INTEGER NOT NULL,
    leased INTEGER NOT NULL,
    PRIMARY KEY (space_id, object_id, collection, field, client_id)
)";

impl View {
    /// Leases a client id of `member` for `field` of `object` in
    /// `collection`: one no writer holds now, the lowest first, or a new
    /// one with a fresh nonce.
    pub fn lease_rich_text(
        &mut self,
        member: MemberId,
        space: SpaceId,
        collection: &str,
        object: ObjectId,
        field: &str,
    ) -> Result<Lease, Error> {
        self.lease_rich_text_preferring(member, space, collection, object, field, None)
    }

    /// Leases a client id as [`View::lease_rich_text`] does, `prefer`
    /// first while no writer holds it: a binding whose worker gave its lease
    /// back takes its own client id again (NOC-647), since the tab that owns
    /// the database runs a new worker once its page is shown again
    /// (NOC-332).
    pub fn lease_rich_text_preferring(
        &mut self,
        member: MemberId,
        space: SpaceId,
        collection: &str,
        object: ObjectId,
        field: &str,
        prefer: Option<u64>,
    ) -> Result<Lease, Error> {
        self.lease_rich_text_avoiding(member, space, collection, object, field, prefer, &[])
    }

    /// Leases a client id as [`View::lease_rich_text_preferring`] does,
    /// but none of `avoid`, even while no writer holds it: an edit waits
    /// under each in a page's outbox, and a writer that leased one would
    /// write other content under the item ids of that edit (RFC 0013,
    /// "When the page goes away: the outbox"; NOC-655).
    #[allow(clippy::too_many_arguments)]
    pub fn lease_rich_text_avoiding(
        &mut self,
        member: MemberId,
        space: SpaceId,
        collection: &str,
        object: ObjectId,
        field: &str,
        prefer: Option<u64>,
        avoid: &[u64],
    ) -> Result<Lease, Error> {
        self.conn.execute(TABLE, [])?;
        let tx = super::write::begin(&mut self.conn)?;
        // A preferred id that is no SQLite integer is no id the table holds.
        let prefer = prefer.and_then(|client| i64::try_from(client).ok());
        let free: Option<(i64, Vec<u8>, i64)> = {
            let mut statement = tx.prepare(
                "SELECT client_id, nonce, clock FROM rich_text_clients
                 WHERE space_id = ?1 AND object_id = ?2 AND collection = ?3 AND field = ?4
                   AND leased = 0
                 ORDER BY client_id IS NOT ?5, client_id",
            )?;
            let rows = statement.query_map(
                params![space.0, object.0, collection, field, prefer],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            let mut first = None;
            for row in rows {
                let row: (i64, Vec<u8>, i64) = row?;
                if !avoid.contains(&(row.0 as u64)) {
                    first = Some(row);
                    break;
                }
            }
            first
        };
        let lease = match free {
            Some((client, nonce, clock)) => Lease {
                space,
                object,
                client: client as u64,
                nonce: nonce.try_into().map_err(|_| corrupt())?,
                clock: clock as u64,
            },
            None => loop {
                let mut nonce = [0u8; 8];
                getrandom::fill(&mut nonce).expect("the platform's secure random generator failed");
                let client = client_id(&member, &nonce);
                if !avoid.contains(&client) {
                    break Lease {
                        space,
                        object,
                        client,
                        nonce,
                        clock: 0,
                    };
                }
            },
        };
        tx.execute(
            "INSERT INTO rich_text_clients
                 (space_id, object_id, collection, field, client_id, nonce, clock, leased)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)
             ON CONFLICT DO UPDATE SET leased = 1",
            params![
                space.0,
                object.0,
                collection,
                field,
                lease.client as i64,
                lease.nonce,
                lease.clock as i64
            ],
        )?;
        tx.commit()?;
        Ok(lease)
    }

    /// The client id `client` of `field` of `object`, as the table holds
    /// it, whether a writer holds it or not; `None` when this member never
    /// leased it for that field. A replay of a page's outbox writes under
    /// it with its nonce (RFC 0013, "When the page goes away: the outbox").
    pub fn rich_text_client(
        &mut self,
        space: SpaceId,
        collection: &str,
        object: ObjectId,
        field: &str,
        client: u64,
    ) -> Result<Option<Lease>, Error> {
        self.conn.execute(TABLE, [])?;
        let Ok(id) = i64::try_from(client) else {
            return Ok(None);
        };
        let row: Option<(Vec<u8>, i64)> = self
            .conn
            .query_row(
                "SELECT nonce, clock FROM rich_text_clients
                 WHERE space_id = ?1 AND object_id = ?2 AND collection = ?3 AND field = ?4
                   AND client_id = ?5",
                params![space.0, object.0, collection, field, id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        row.map(|(nonce, clock)| {
            Ok(Lease {
                space,
                object,
                client,
                nonce: nonce.try_into().map_err(|_| corrupt())?,
                clock: clock as u64,
            })
        })
        .transpose()
    }

    /// Gives `lease` back, with the clock its writer reached; the clock
    /// kept never moves back.
    pub fn release_rich_text(&mut self, lease: &Lease, clock: u64) -> Result<(), Error> {
        self.conn.execute(TABLE, [])?;
        self.conn.execute(
            "UPDATE rich_text_clients SET leased = 0, clock = MAX(clock, ?3)
             WHERE space_id = ?1 AND object_id = ?2 AND client_id = ?4",
            params![
                lease.space.0,
                lease.object.0,
                i64::try_from(clock).map_err(|_| corrupt())?,
                lease.client as i64
            ],
        )?;
        Ok(())
    }
}

fn corrupt() -> Error {
    Error::Corrupt(crate::texts::UNREADABLE_MERGE_STATE)
}
