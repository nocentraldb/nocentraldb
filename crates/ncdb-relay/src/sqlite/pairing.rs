//! The SQLite backend's pairing mailbox (RFC 0019, "In the backend"): one
//! row of `mailbox_records` per identity, one row of `pairings` per
//! request or wait, and one row of `pairing_challenges` per challenged
//! request, deleted with it. Each conditional write is one write
//! transaction that reads what its condition needs before it writes. A row
//! past its until counts as gone, and a sweep deletes it.

use ncdb_core::ids::MemberId;
use rusqlite::{Connection, OptionalExtension, params};

use super::{SqliteStore, array, failed, immediate, int, unsigned};
use crate::store::StoreError;
use crate::store::pairing::{
    Challenge, Challenged, Close, Lapsed, MAILBOX_PLACES, NewPairing, Opened, Pairing,
    PairingState, PairingStore, Replaced, RequestId, StoredRecord,
};

/// `pairings.state`: neither answered nor declined.
const OPEN: i64 = 0;
/// `pairings.state`: answered, with the sealed answer in `answer`.
const ANSWERED: i64 = 1;
/// `pairings.state`: declined.
const DECLINED: i64 = 2;

/// The columns of a `pairings` row and its challenge, in this order, from
/// `pairings p LEFT JOIN pairing_challenges c`.
const COLUMNS: &str = "p.id, p.identity, p.member, p.posted_at, p.until, p.wait, p.sealed, \
                       p.state, p.answer, c.first, c.second, c.member";

/// The rows of `pairings`, each with its challenge if it has one.
const FROM: &str = "pairings p LEFT JOIN pairing_challenges c ON c.id = p.id";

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
    Option<i64>,
    Option<i64>,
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
        row.get(9)?,
        row.get(10)?,
        row.get(11)?,
    ))
}

fn pairing(
    (id, identity, member, posted_at, until, wait, sealed, state, answer, first, second, by): Columns,
) -> Result<Pairing, StoreError> {
    let challenge = match (first, second, by) {
        (Some(first), Some(second), Some(by)) => Some(Challenge {
            positions: [position(first)?, position(second)?],
            member: MemberId(array(by)?),
        }),
        (None, None, None) => None,
        _ => return Err(StoreError("a stored challenge is incomplete".into())),
    };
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
        challenge,
    })
}

fn position(stored: i64) -> Result<u8, StoreError> {
    u8::try_from(stored).map_err(|_| StoreError("a stored position is out of range".into()))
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
        let held: Option<(Vec<u8>, Vec<u8>, bool)> = tx
            .query_row(
                "SELECT id, identity, wait FROM pairings
                 WHERE member = ?1 AND state = ?2 AND until > ?3",
                params![new.member.0, OPEN, int(now)],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(failed("open pairing"))?;
        // A new request takes the place of its member's open request; a
        // wait neither replaces nor is replaced.
        let replaced = match held {
            None => None,
            Some((_, _, true)) => return Ok(Opened::MemberBusy),
            Some(_) if new.sealed.is_none() => return Ok(Opened::MemberBusy),
            Some((id, identity, false)) => Some(Replaced {
                id: RequestId(array(id)?),
                identity: array(identity)?,
                wait: false,
            }),
        };
        let leaving = replaced.map_or_else(Vec::new, |r| r.id.0.to_vec());
        let (open, oldest): (i64, Option<i64>) = tx
            .query_row(
                "SELECT COUNT(*), MIN(until) FROM pairings
                 WHERE identity = ?1 AND state = ?2 AND until > ?3 AND id != ?4",
                params![new.identity, OPEN, int(now), leaving],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(failed("open pairing"))?;
        if unsigned(open) >= MAILBOX_PLACES as u64 {
            return Ok(Opened::MailboxFull {
                oldest_until: oldest.map_or(now, unsigned),
            });
        }
        if let Some(replaced) = replaced {
            tx.execute("DELETE FROM pairings WHERE id = ?1", [replaced.id.0])
                .map_err(failed("replace pairing"))?;
            tx.execute(
                "DELETE FROM pairing_challenges WHERE id = ?1",
                [replaced.id.0],
            )
            .map_err(failed("replace pairing"))?;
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
        Ok(replaced.map_or(Opened::Opened, Opened::Replaced))
    }

    async fn pairing(&self, id: RequestId, now: u64) -> Result<Option<Pairing>, StoreError> {
        let sql = format!("SELECT {COLUMNS} FROM {FROM} WHERE p.id = ?1 AND p.until > ?2");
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
            "SELECT {COLUMNS} FROM {FROM}
             WHERE p.identity = ?1 AND p.wait = 0 AND p.state = ?2 AND p.until > ?3
             ORDER BY p.posted_at, p.id"
        );
        select(&self.connection(), &sql, params![identity, OPEN, int(now)])
    }

    async fn challenge_request(
        &self,
        id: RequestId,
        identity: [u8; 32],
        challenge: Challenge,
        now: u64,
    ) -> Result<Challenged, StoreError> {
        let mut connection = self.connection();
        let tx = immediate(&mut connection)?;
        let open: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM pairings
                 WHERE id = ?1 AND identity = ?2 AND wait = 0 AND state = ?3 AND until > ?4)",
                params![id.0, identity, OPEN, int(now)],
                |row| row.get(0),
            )
            .map_err(failed("challenge pairing"))?;
        if !open {
            return Ok(Challenged::NotOpen);
        }
        let [first, second] = challenge.positions;
        let stored = tx
            .execute(
                "INSERT OR IGNORE INTO pairing_challenges (id, first, second, member)
                 VALUES (?1, ?2, ?3, ?4)",
                params![id.0, first, second, challenge.member.0],
            )
            .map_err(failed("challenge pairing"))?;
        tx.commit().map_err(failed("challenge pairing"))?;
        Ok(match stored {
            1 => Challenged::Taken,
            _ => Challenged::Already,
        })
    }

    async fn close_request(
        &self,
        id: RequestId,
        identity: [u8; 32],
        by: MemberId,
        close: Close,
        now: u64,
    ) -> Result<bool, StoreError> {
        let connection = self.connection();
        // Only the member that challenged a request closes it, once it is
        // challenged (RFC 0019, "The challenge").
        let open = "id = ?3 AND identity = ?4 AND wait = 0 AND state = ?5 AND until > ?6
             AND NOT EXISTS (SELECT 1 FROM pairing_challenges c
                             WHERE c.id = pairings.id AND c.member <> ?7)";
        let changed = match close {
            Close::Answer(sealed) => connection.execute(
                &format!("UPDATE pairings SET state = ?1, answer = ?2 WHERE {open}"),
                params![ANSWERED, sealed, id.0, identity, OPEN, int(now), by.0],
            ),
            // A decline deletes the sealed request at once (RFC 0019, "How
            // long a request lives"); the row stays until it lapses, so
            // that its poster still learns it was declined.
            Close::Decline => connection.execute(
                &format!("UPDATE pairings SET state = ?1, sealed = ?2 WHERE {open}"),
                params![
                    DECLINED,
                    None::<Vec<u8>>,
                    id.0,
                    identity,
                    OPEN,
                    int(now),
                    by.0
                ],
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
        let mut connection = self.connection();
        let tx = immediate(&mut connection)?;
        let sql = format!(
            "SELECT {COLUMNS} FROM {FROM}
             WHERE p.id = ?1 AND p.member = ?2 AND p.state = ?3 AND p.until > ?4"
        );
        let found = select(&tx, &sql, params![id.0, member.0, OPEN, int(now)])?;
        let Some(pairing) = found.into_iter().next() else {
            return Ok(None);
        };
        tx.execute("DELETE FROM pairings WHERE id = ?1", [id.0])
            .map_err(failed("withdraw pairing"))?;
        tx.execute("DELETE FROM pairing_challenges WHERE id = ?1", [id.0])
            .map_err(failed("withdraw pairing"))?;
        tx.commit().map_err(failed("withdraw pairing"))?;
        Ok(Some(pairing))
    }

    async fn sweep_pairings(&self, now: u64) -> Result<Vec<Lapsed>, StoreError> {
        self.sweep("p.until <= ?1", params![int(now)])
    }

    async fn sweep_mailbox(&self, identity: [u8; 32], now: u64) -> Result<Vec<Lapsed>, StoreError> {
        self.sweep(
            "p.until <= ?1 AND p.identity = ?2",
            params![int(now), identity],
        )
    }
}

impl SqliteStore {
    /// Deletes the requests and waits `condition` selects, with their
    /// challenges, in one write transaction, and returns them.
    fn sweep(
        &self,
        condition: &str,
        params: impl rusqlite::Params + Copy,
    ) -> Result<Vec<Lapsed>, StoreError> {
        let mut connection = self.connection();
        let tx = immediate(&mut connection)?;
        let sql = format!("SELECT {COLUMNS} FROM {FROM} WHERE {condition}");
        let deleted = select(&tx, &sql, params)?;
        for pairing in &deleted {
            tx.execute("DELETE FROM pairings WHERE id = ?1", [pairing.id.0])
                .map_err(failed("sweep pairings"))?;
            tx.execute(
                "DELETE FROM pairing_challenges WHERE id = ?1",
                [pairing.id.0],
            )
            .map_err(failed("sweep pairings"))?;
        }
        tx.commit().map_err(failed("sweep pairings"))?;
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
