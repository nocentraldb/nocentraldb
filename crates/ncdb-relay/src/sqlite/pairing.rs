//! The SQLite backend's pairing mailbox (RFC 0019, "In the backend"): one
//! row of `mailbox_records` per identity, and one row of `pairings` per
//! request or wait. Each conditional write is one write transaction that
//! reads what its condition needs before it writes. A row past its until
//! counts as gone, and a sweep deletes it.

use ncdb_core::ids::MemberId;
use rusqlite::{Connection, OptionalExtension, params};

use super::{SqliteStore, array, failed, immediate, int, unsigned};
use crate::store::StoreError;
use crate::store::pairing::{
    Close, Lapsed, MAILBOX_PLACES, NewPairing, Opened, Pairing, PairingState, PairingStore,
    RequestId, StoredRecord,
};

/// `pairings.state`: neither answered nor declined.
const OPEN: i64 = 0;
/// `pairings.state`: answered, with the sealed answer in `answer`.
const ANSWERED: i64 = 1;
/// `pairings.state`: declined.
const DECLINED: i64 = 2;

/// The columns of a `pairings` row, in this order.
const COLUMNS: &str = "id, identity, member, posted_at, until, wait, sealed, state, answer";

type Columns = (
    Vec<u8>,
    Vec<u8>,
    Vec<u8>,
    i64,
    i64,
    bool,
    Option<Vec<u8>>,
    i64,
    Option<Vec<u8>>,
);

fn columns(row: &rusqlite::Row<'_>) -> rusqlite::Result<Columns> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
    ))
}

fn pairing(
    (id, identity, member, posted_at, until, wait, sealed, state, answer): Columns,
) -> Result<Pairing, StoreError> {
    let state = match (state, answer) {
        (OPEN, _) => PairingState::Open,
        (ANSWERED, Some(answer)) => PairingState::Answered(answer),
        (DECLINED, _) => PairingState::Declined,
        _ => return Err(StoreError("a stored pairing has no valid state".into())),
    };
    Ok(Pairing {
        id: RequestId(array(id)?),
        identity: array(identity)?,
        member: MemberId(array(member)?),
        posted_at: unsigned(posted_at),
        until: unsigned(until),
        wait,
        sealed,
        state,
    })
}

/// The rows `sql` selects with `params`, in its order.
fn select(
    connection: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<Pairing>, StoreError> {
    let mut statement = connection.prepare(sql).map_err(failed("pairings"))?;
    let rows = statement
        .query_map(params, columns)
        .map_err(failed("pairings"))?;
    rows.map(|row| pairing(row.map_err(failed("pairings"))?))
        .collect()
}

impl PairingStore for SqliteStore {
    async fn mailbox_record(&self, identity: [u8; 32]) -> Result<Option<StoredRecord>, StoreError> {
        self.connection()
            .query_row(
                "SELECT number, record FROM mailbox_records WHERE identity = ?1",
                [identity],
                |row| {
                    Ok(StoredRecord {
                        number: unsigned(row.get(0)?),
                        bytes: row.get(1)?,
                    })
                },
            )
            .optional()
            .map_err(failed("mailbox record"))
    }

    async fn put_mailbox_record(
        &self,
        identity: [u8; 32],
        record: StoredRecord,
    ) -> Result<bool, StoreError> {
        let mut connection = self.connection();
        let tx = immediate(&mut connection)?;
        let stored: Option<i64> = tx
            .query_row(
                "SELECT number FROM mailbox_records WHERE identity = ?1",
                [identity],
                |row| row.get(0),
            )
            .optional()
            .map_err(failed("mailbox record"))?;
        if stored.is_some_and(|stored| unsigned(stored) >= record.number) {
            return Ok(false);
        }
        tx.execute(
            "INSERT OR REPLACE INTO mailbox_records (identity, number, record)
             VALUES (?1, ?2, ?3)",
            params![identity, int(record.number), record.bytes],
        )
        .map_err(failed("put mailbox record"))?;
        tx.commit().map_err(failed("put mailbox record"))?;
        Ok(true)
    }

    async fn open_pairing(&self, new: NewPairing, now: u64) -> Result<Opened, StoreError> {
        let mut connection = self.connection();
        let tx = immediate(&mut connection)?;
        let busy: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM pairings
                 WHERE member = ?1 AND state = ?2 AND until > ?3)",
                params![new.member.0, OPEN, int(now)],
                |row| row.get(0),
            )
            .map_err(failed("open pairing"))?;
        if busy {
            return Ok(Opened::MemberBusy);
        }
        let (open, oldest): (i64, Option<i64>) = tx
            .query_row(
                "SELECT COUNT(*), MIN(until) FROM pairings
                 WHERE identity = ?1 AND state = ?2 AND until > ?3",
                params![new.identity, OPEN, int(now)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(failed("open pairing"))?;
        if unsigned(open) >= MAILBOX_PLACES as u64 {
            return Ok(Opened::MailboxFull {
                oldest_until: oldest.map_or(now, unsigned),
            });
        }
        tx.execute(
            "INSERT INTO pairings (id, identity, member, posted_at, until, wait, sealed, state)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                new.id.0,
                new.identity,
                new.member.0,
                int(new.posted_at),
                int(new.until),
                new.sealed.is_none(),
                new.sealed,
                OPEN
            ],
        )
        .map_err(failed("open pairing"))?;
        tx.commit().map_err(failed("open pairing"))?;
        Ok(Opened::Opened)
    }

    async fn pairing(&self, id: RequestId, now: u64) -> Result<Option<Pairing>, StoreError> {
        let sql = format!("SELECT {COLUMNS} FROM pairings WHERE id = ?1 AND until > ?2");
        Ok(select(&self.connection(), &sql, params![id.0, int(now)])?
            .into_iter()
            .next())
    }

    async fn open_requests(
        &self,
        identity: [u8; 32],
        now: u64,
    ) -> Result<Vec<Pairing>, StoreError> {
        let sql = format!(
            "SELECT {COLUMNS} FROM pairings
             WHERE identity = ?1 AND wait = 0 AND state = ?2 AND until > ?3
             ORDER BY posted_at, id"
        );
        select(&self.connection(), &sql, params![identity, OPEN, int(now)])
    }

    async fn close_request(
        &self,
        id: RequestId,
        identity: [u8; 32],
        close: Close,
        now: u64,
    ) -> Result<bool, StoreError> {
        let connection = self.connection();
        let changed = match close {
            Close::Answer(sealed) => connection.execute(
                "UPDATE pairings SET state = ?1, answer = ?2
                 WHERE id = ?3 AND identity = ?4 AND wait = 0 AND state = ?5 AND until > ?6",
                params![ANSWERED, sealed, id.0, identity, OPEN, int(now)],
            ),
            // A decline deletes the sealed request at once (RFC 0019, "How
            // long a request lives"); the row stays until it lapses, so
            // that its poster still learns it was declined.
            Close::Decline => connection.execute(
                "UPDATE pairings SET state = ?1, sealed = NULL
                 WHERE id = ?2 AND identity = ?3 AND wait = 0 AND state = ?4 AND until > ?5",
                params![DECLINED, id.0, identity, OPEN, int(now)],
            ),
        }
        .map_err(failed("close pairing"))?;
        Ok(changed == 1)
    }

    async fn answer_wait(
        &self,
        identity: [u8; 32],
        member: MemberId,
        sealed: Vec<u8>,
        now: u64,
    ) -> Result<Option<RequestId>, StoreError> {
        self.connection()
            .query_row(
                "UPDATE pairings SET state = ?1, answer = ?2
                 WHERE identity = ?3 AND member = ?4 AND wait = 1 AND state = ?5 AND until > ?6
                 RETURNING id",
                params![ANSWERED, sealed, identity, member.0, OPEN, int(now)],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()
            .map_err(failed("answer wait"))?
            .map(|id| Ok(RequestId(array(id)?)))
            .transpose()
    }

    async fn withdraw(
        &self,
        id: RequestId,
        member: MemberId,
        now: u64,
    ) -> Result<Option<Pairing>, StoreError> {
        let sql = format!(
            "DELETE FROM pairings
             WHERE id = ?1 AND member = ?2 AND state = ?3 AND until > ?4
             RETURNING {COLUMNS}"
        );
        let deleted = select(
            &self.connection(),
            &sql,
            params![id.0, member.0, OPEN, int(now)],
        )?;
        Ok(deleted.into_iter().next())
    }

    async fn sweep_pairings(&self, now: u64) -> Result<Vec<Lapsed>, StoreError> {
        let sql = format!("DELETE FROM pairings WHERE until <= ?1 RETURNING {COLUMNS}");
        let deleted = select(&self.connection(), &sql, [int(now)])?;
        Ok(deleted.into_iter().map(lapsed).collect())
    }

    async fn sweep_mailbox(&self, identity: [u8; 32], now: u64) -> Result<Vec<Lapsed>, StoreError> {
        let sql =
            format!("DELETE FROM pairings WHERE identity = ?1 AND until <= ?2 RETURNING {COLUMNS}");
        let deleted = select(&self.connection(), &sql, params![identity, int(now)])?;
        Ok(deleted.into_iter().map(lapsed).collect())
    }
}

/// What a sweep reports of a request or a wait it deleted.
fn lapsed(pairing: Pairing) -> Lapsed {
    Lapsed {
        id: pairing.id,
        identity: pairing.identity,
        wait: pairing.wait,
        open: pairing.state == PairingState::Open,
    }
}
