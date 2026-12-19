//! The pairing requests this device challenged (RFC 0019, "The challenge";
//! pm, 2026-12-17, NOC-934). When the account's device draws the positions
//! for a request, it keeps the invitation it holds for that request id, and
//! keeps that invitation and the positions across a restart, until the
//! request closes.
//!
//! The table `pairing_challenges` holds one row per request id:
//! `request_id`, the 16 bytes the relay gave the request; `sealed`, the
//! sealed request the device held when it drew the positions, so that it
//! tells a request replayed with other bytes under that id; `invitation`,
//! the invitation that request opened to; `posted_at` and `until`, the
//! relay's times in milliseconds since the Unix epoch; `first` and
//! `second`, the positions; and `wrong_answers`, how many pairs of typed
//! words did not match, so that a restart gives no new attempts. The
//! sealed request and the invitation are public bytes: the invitation
//! holds the new member's public keys and no secret.
//!
//! Like `shreds_held`, it lives in the member's SQLite file beside the view
//! but is no part of it: no fold computes it, so neither folding the log
//! again nor a rebuild touches it. A database from before the table gains
//! it, empty, the next time it opens (`CREATE TABLE IF NOT EXISTS`), and a
//! core that does not know it ignores it, so the view format version stays
//! as it is.

use rusqlite::{OptionalExtension, params};

use super::{Error, View};
use crate::texts;

/// A pairing request this device challenged, as it keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingChallengeRecord {
    /// The request's id at the relay.
    pub request: [u8; 16],
    /// The sealed request the device held when it drew the positions.
    pub sealed: Vec<u8>,
    /// The invitation that request opened to, as its bytes.
    pub invitation: Vec<u8>,
    /// When the relay accepted the request, by its clock.
    pub posted_at: u64,
    /// When the request lapses, by the relay's clock.
    pub until: u64,
    /// The two positions the device drew, from 1 to 32, increasing.
    pub positions: [u8; 2],
    /// How many pairs of typed words did not match.
    pub wrong_answers: u8,
}

/// The columns of a row, in this order.
const COLUMNS: &str =
    "request_id, sealed, invitation, posted_at, until, first, second, wrong_answers";

type Columns = (Vec<u8>, Vec<u8>, Vec<u8>, i64, i64, i64, i64, i64);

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
    ))
}

fn corrupt() -> Error {
    Error::Corrupt(texts::UNREADABLE_PAIRING_CHALLENGE)
}

fn record(
    (request, sealed, invitation, posted_at, until, first, second, wrong): Columns,
) -> Result<PairingChallengeRecord, Error> {
    let small = |n: i64| u8::try_from(n).map_err(|_| corrupt());
    let time = |n: i64| u64::try_from(n).map_err(|_| corrupt());
    // Two different positions from 1 to 32, increasing, or the record
    // cannot be restored.
    let positions = [small(first)?, small(second)?];
    if positions[0] < 1 || positions[1] > 32 || positions[0] >= positions[1] {
        return Err(corrupt());
    }
    Ok(PairingChallengeRecord {
        request: request.try_into().map_err(|_| corrupt())?,
        sealed,
        invitation,
        posted_at: time(posted_at)?,
        until: time(until)?,
        positions,
        wrong_answers: small(wrong)?,
    })
}

fn integer(n: u64) -> Result<i64, Error> {
    i64::try_from(n).map_err(|_| corrupt())
}

impl View {
    /// Keeps `record` for its request id, unless a record is kept for that
    /// id already: then it leaves that one as it is. Whether it kept it.
    pub fn keep_pairing_challenge(
        &mut self,
        record: &PairingChallengeRecord,
    ) -> Result<bool, Error> {
        let [first, second] = record.positions;
        let kept = self.conn.execute(
            "INSERT INTO pairing_challenges
             (request_id, sealed, invitation, posted_at, until, first, second, wrong_answers)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (request_id) DO NOTHING",
            params![
                record.request,
                record.sealed,
                record.invitation,
                integer(record.posted_at)?,
                integer(record.until)?,
                first,
                second,
                record.wrong_answers
            ],
        )?;
        Ok(kept == 1)
    }

    /// The record kept for the request `id`, if any.
    pub fn pairing_challenge(&self, id: [u8; 16]) -> Result<Option<PairingChallengeRecord>, Error> {
        let row = self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM pairing_challenges WHERE request_id = ?1"),
                [id],
                columns,
            )
            .optional()?;
        row.map(record).transpose()
    }

    /// Every record kept that reads, in the order the relay accepted their
    /// requests. A row that does not read is left out: each such row fails
    /// alone, in [`View::pairing_challenge`].
    pub fn pairing_challenges(&self) -> Result<Vec<PairingChallengeRecord>, Error> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM pairing_challenges ORDER BY posted_at, request_id"
        ))?;
        let rows = statement.query_map([], columns)?;
        let mut kept = Vec::new();
        for row in rows {
            if let Ok(record) = record(row?) {
                kept.push(record);
            }
        }
        Ok(kept)
    }

    /// Forgets every record whose request lapsed at or before `now`, by the
    /// stored until, and every record whose until cannot be read, each row
    /// on its own: a row that does not read otherwise still lapses by its
    /// until.
    pub fn forget_lapsed_pairing_challenges(&mut self, now: u64) -> Result<(), Error> {
        let now = integer(now)?;
        self.conn.execute(
            "DELETE FROM pairing_challenges WHERE until <= ?1 OR until < 0",
            [now],
        )?;
        Ok(())
    }

    /// Counts one more pair of typed words that did not match for the
    /// request `id`, and returns how many there are now; `None` when no
    /// record is kept for it.
    pub fn count_wrong_pairing_answer(&mut self, id: [u8; 16]) -> Result<Option<u8>, Error> {
        let count: Option<i64> = self
            .conn
            .query_row(
                "UPDATE pairing_challenges SET wrong_answers = wrong_answers + 1
                 WHERE request_id = ?1 RETURNING wrong_answers",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        count
            .map(|n| u8::try_from(n).map_err(|_| corrupt()))
            .transpose()
    }

    /// Forgets the record kept for the request `id`, once the request
    /// closed. Nothing happens when none is kept.
    pub fn forget_pairing_challenge(&mut self, id: [u8; 16]) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM pairing_challenges WHERE request_id = ?1", [id])?;
        Ok(())
    }
}
