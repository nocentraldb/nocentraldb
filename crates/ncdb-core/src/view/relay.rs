//! The relay's answers in the member's log (RFC 0002, "The log on disk"; RFC
//! 0007, "Island mode"): the relay position of each change the relay holds, and
//! the relay's refusal of a change (RFC 0002, "A change the relay refuses after
//! the member folded it"), in the `log` table's `relay_position` and
//! `relay_refusal` columns. Neither changes a change's state: no other member
//! sees the relay's answer.
//!
//! The relay epoch those positions belong to sits in `meta` under
//! `relay_epoch` (NOC-145), so a reopened database knows whether its
//! positions still hold (RFC 0007, "Restores and the relay epoch"). A
//! space's cursor is derived from the positions, not stored.

use std::collections::BTreeMap;

use rusqlite::{OptionalExtension, params};

use super::schema;
use super::{Error, View};
use crate::change::Change;
use crate::ids::MemberId;
use crate::ids::{ChangeId, SpaceId};
use crate::log::{Log, RelayCounts, RelayRefusal};
use crate::texts;

impl View {
    /// The changes of `space` the relay has neither confirmed nor refused,
    /// in local order: what a member pushes (RFC 0007, "Island mode",
    /// step 2).
    pub fn unconfirmed(&self, space: SpaceId) -> Result<Vec<Change>, Error> {
        self.frames(
            "SELECT frame FROM log WHERE space_id = ?1
             AND relay_position IS NULL AND relay_refusal IS NULL
             ORDER BY local_position",
            space,
        )
    }

    /// At most `limit` changes of `space` the relay has neither confirmed
    /// nor refused, in local order, each with its local position: those
    /// after the position `after` and up to `through`. A push walks the
    /// unconfirmed changes this way, a push at a time, so it never holds
    /// all of them at once (NOC-519).
    pub fn unconfirmed_between(
        &self,
        space: SpaceId,
        after: u64,
        through: u64,
        limit: usize,
    ) -> Result<Vec<(u64, Change)>, Error> {
        let position = |p: u64| i64::try_from(p).unwrap_or(i64::MAX);
        let mut statement = self.conn.prepare(UNCONFIRMED_BETWEEN)?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut rows =
            statement.query(params![space.0, position(after), position(through), limit])?;
        let mut changes = Vec::new();
        while let Some(row) = rows.next()? {
            let at = u64::try_from(row.get::<_, i64>(0)?)
                .map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_FRAME))?;
            let frame: Vec<u8> = row.get(1)?;
            let change =
                Change::decode(&frame).map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_FRAME))?;
            changes.push((at, change));
        }
        Ok(changes)
    }

    /// What a push of `space` reads next: [`View::unconfirmed_between`],
    /// which a read that starts at or before [`View::unconfirmed_after`]
    /// moves forward, up to the first change it found, or up to `through`
    /// when it found none (NOC-819).
    pub fn unconfirmed_to_push(
        &mut self,
        space: SpaceId,
        after: u64,
        through: u64,
        limit: usize,
    ) -> Result<Vec<(u64, Change)>, Error> {
        let changes = self.unconfirmed_between(space, after, through, limit)?;
        if after <= self.unconfirmed_after(space) {
            let done = changes.first().map_or(through, |(at, _)| at - 1);
            let start = self.unconfirmed_after.entry(space).or_insert(0);
            *start = (*start).max(done);
        }
        Ok(changes)
    }

    /// Where a push of `space` starts reading: a local position up to
    /// which the relay confirmed or refused every change of the space, so
    /// a push reads only what came since, not the space's whole log
    /// (NOC-819). The view keeps it in memory: a push's read moves it
    /// forward ([`View::unconfirmed_to_push`]), a change that becomes unconfirmed
    /// again moves it back, and a view opened again starts at 0.
    pub fn unconfirmed_after(&self, space: SpaceId) -> u64 {
        self.unconfirmed_after.get(&space).copied().unwrap_or(0)
    }

    /// The local position of the newest change the log of `space` holds,
    /// or 0 when it holds none. It walks the space's rows; a push ends at
    /// [`View::newest_local_position`] instead (NOC-819).
    pub fn last_local_position(&self, space: SpaceId) -> Result<u64, Error> {
        let last: Option<i64> = self
            .conn
            .query_row(LAST_LOCAL_POSITION, [space.0], |row| row.get(0))?;
        Ok(last.and_then(|p| u64::try_from(p).ok()).unwrap_or(0))
    }

    /// The local position of the newest change the log holds, of any
    /// space, or 0 when it holds none: where a push that starts now ends.
    /// A push reads only its space's changes up to there, so the newest
    /// change of all serves every space, and SQLite finds it at the end of
    /// the table without walking the space's rows (NOC-819).
    pub fn newest_local_position(&self) -> Result<u64, Error> {
        let last: Option<i64> = self
            .conn
            .query_row(NEWEST_LOCAL_POSITION, [], |row| row.get(0))?;
        Ok(last.and_then(|p| u64::try_from(p).ok()).unwrap_or(0))
    }

    /// The changes of `space` the relay refused, in local order, with the
    /// relay's code.
    pub fn refused(&self, space: SpaceId) -> Result<Vec<(Change, RelayRefusal)>, Error> {
        let mut statement = self.conn.prepare(
            "SELECT frame, relay_refusal FROM log WHERE space_id = ?1
             AND relay_refusal IS NOT NULL ORDER BY local_position",
        )?;
        let mut rows = statement.query([space.0])?;
        let mut refused = Vec::new();
        while let Some(row) = rows.next()? {
            let frame: Vec<u8> = row.get(0)?;
            let change =
                Change::decode(&frame).map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_FRAME))?;
            refused.push((change, RelayRefusal(row.get(1)?)));
        }
        Ok(refused)
    }

    /// When the member wrote the change `id` of `space`, in milliseconds
    /// since the Unix epoch: `None` for a change it received, or one it
    /// wrote before the log kept the time (NOC-231).
    pub fn written_at(&self, space: SpaceId, id: ChangeId) -> Option<u64> {
        self.conn
            .query_row(
                "SELECT written_at FROM log WHERE space_id = ?1 AND change_id = ?2",
                params![space.0, id.0],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
            .map(|at| u64::try_from(at).unwrap_or(0))
    }

    /// The time of the oldest change the member wrote that has no relay
    /// position, in any space: what would be lost first if the copy were
    /// deleted now (RFC 0006, "What the SDK reports"). A change the relay
    /// refused counts, since it exists only on this device.
    ///
    /// Each log keeps it as changes are written and confirmed, so the
    /// SDK, which reads it after every write, reads no row (NOC-439).
    pub fn oldest_unconfirmed_own(&self) -> Result<Option<u64>, Error> {
        Ok(self
            .logs
            .values()
            .filter_map(Log::oldest_unconfirmed_written)
            .min())
    }

    /// The relay position of a change, once the relay confirmed it.
    pub fn relay_position(&self, space: SpaceId, id: ChangeId) -> Option<u64> {
        self.conn
            .query_row(
                "SELECT relay_position FROM log WHERE space_id = ?1 AND change_id = ?2",
                params![space.0, id.0],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
            .and_then(|position| u64::try_from(position).ok())
    }

    /// The relay's refusal of a change, when one was recorded.
    pub fn relay_refusal(&self, space: SpaceId, id: ChangeId) -> Option<RelayRefusal> {
        self.logs.get(&space)?.relay_refusal(id).cloned()
    }

    /// How many of `author`'s changes in `space` the relay has neither
    /// confirmed nor refused, and how many it refused (NOC-147): what
    /// [`View::unconfirmed`] and [`View::refused`] hold of that author,
    /// kept as changes are received, confirmed and refused, so reading
    /// them decodes nothing.
    pub fn relay_counts(&self, space: SpaceId, author: MemberId) -> RelayCounts {
        self.logs
            .get(&space)
            .map(|log| log.relay_counts(author))
            .unwrap_or_default()
    }

    /// Records the relay position of a change the log holds: the relay
    /// accepted it there, or already held it there.
    pub fn confirm(&mut self, space: SpaceId, id: ChangeId, position: u64) -> Result<(), Error> {
        let position = i64::try_from(position)
            .map_err(|_| Error::Corrupt(texts::UNREADABLE_RELAY_POSITION))?;
        self.conn.execute(
            "UPDATE log SET relay_position = ?3 WHERE space_id = ?1 AND change_id = ?2",
            params![space.0, id.0, position],
        )?;
        if let Some(log) = self.logs.get_mut(&space) {
            log.record_relay_confirmation(id);
        }
        Ok(())
    }

    /// Records the relay's refusal of a change the log holds, by its RFC
    /// 0007 code. The change keeps its state and stays folded (RFC 0002, "A change
    /// the relay refuses after the member folded it").
    pub fn refuse(&mut self, space: SpaceId, id: ChangeId, code: &str) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE log SET relay_refusal = ?3 WHERE space_id = ?1 AND change_id = ?2",
            params![space.0, id.0, code],
        )?;
        if let Some(log) = self.logs.get_mut(&space) {
            log.record_relay_refusal(id, RelayRefusal(code.to_owned()));
        }
        Ok(())
    }

    /// Forgets the relay's refusal of a change the log holds, because the
    /// member's own fold newly accepts it and pushes it to the relay once more
    /// (RFC 0008, "How the relay applies the rules"). The change keeps its
    /// state; until the relay answers again, it is unconfirmed, unless the
    /// relay already holds it.
    pub fn clear_refusal(&mut self, space: SpaceId, id: ChangeId) -> Result<(), Error> {
        let at: Option<i64> = self
            .conn
            .query_row(
                "SELECT local_position FROM log WHERE space_id = ?1 AND change_id = ?2",
                params![space.0, id.0],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(start) = self.unconfirmed_after.get_mut(&space)
            && let Some(at) = at.and_then(|at| u64::try_from(at).ok())
        {
            *start = (*start).min(at.saturating_sub(1));
        }
        self.conn.execute(
            "UPDATE log SET relay_refusal = NULL WHERE space_id = ?1 AND change_id = ?2",
            params![space.0, id.0],
        )?;
        if let Some(log) = self.logs.get_mut(&space) {
            log.clear_relay_refusal(id);
        }
        Ok(())
    }

    /// The relay epoch the relay positions in the log belong to, once
    /// one was set.
    pub fn relay_epoch(&self) -> Result<Option<[u8; 16]>, Error> {
        let Some(text) = schema::meta(&self.conn, RELAY_EPOCH)? else {
            return Ok(None);
        };
        let mut epoch = [0; 16];
        let ok = text.len() == 32
            && epoch.iter_mut().enumerate().all(|(i, byte)| {
                u8::from_str_radix(&text[2 * i..2 * i + 2], 16)
                    .map(|b| *byte = b)
                    .is_ok()
            });
        match ok {
            true => Ok(Some(epoch)),
            false => Err(Error::Corrupt(texts::UNREADABLE_RELAY_EPOCH)),
        }
    }

    /// Keeps `epoch` as the relay epoch the relay positions belong to.
    pub fn set_relay_epoch(&mut self, epoch: [u8; 16]) -> Result<(), Error> {
        let text: String = epoch.iter().map(|b| format!("{b:02x}")).collect();
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT DO UPDATE SET value = excluded.value",
            [RELAY_EPOCH, &text],
        )?;
        self.epoch_seen = Some(epoch);
        Ok(())
    }

    /// The cursor of `space`: the highest relay position up to which the
    /// log holds the change of every position, or 0 when it holds no
    /// change at position one. It is derived, not stored, so it can be
    /// lower than the highest position folded (when a pulled entry never
    /// reached the log) but never higher: a member that pulls from it
    /// skips no change.
    pub fn relay_cursor(&self, space: SpaceId) -> Result<u64, Error> {
        Ok(self.relay_cursors()?.get(&space).copied().unwrap_or(0))
    }

    /// The cursor of every space whose log holds a change the relay
    /// confirmed, as [`View::relay_cursor`] gives it; a space missing here
    /// has cursor 0. One pass over the log table, in its own order, reads
    /// them all: walking a space's rows through the `(space_id,
    /// change_id)` index looks each row up at a random place of the table,
    /// which a browser's small page cache made cost more than linearly in
    /// the number of changes (NOC-694).
    pub fn relay_cursors(&self) -> Result<BTreeMap<SpaceId, u64>, Error> {
        let mut statement = self.conn.prepare(
            "SELECT space_id, relay_position FROM log NOT INDEXED
             WHERE relay_position IS NOT NULL",
        )?;
        let mut rows = statement.query([])?;
        let mut positions: BTreeMap<SpaceId, Vec<u64>> = BTreeMap::new();
        while let Some(row) = rows.next()? {
            let space: [u8; 16] = row
                .get::<_, Vec<u8>>(0)?
                .try_into()
                .map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_SPACE))?;
            let position = u64::try_from(row.get::<_, i64>(1)?)
                .map_err(|_| Error::Corrupt(texts::UNREADABLE_RELAY_POSITION))?;
            positions.entry(SpaceId(space)).or_default().push(position);
        }
        Ok(positions
            .into_iter()
            .map(|(space, positions)| (space, cursor(&positions)))
            .collect())
    }

    /// Forgets every relay position, of every space: the relay's epoch
    /// changed, so no position it gave holds any more (RFC 0007, "Restores
    /// and the relay epoch"). Refusals stay.
    pub fn forget_relay_positions(&mut self) -> Result<(), Error> {
        self.conn
            .execute("UPDATE log SET relay_position = NULL", [])?;
        self.forget_relay_confirmations();
        Ok(())
    }

    /// Forgets every confirmation the view holds in memory, as
    /// [`View::forget_relay_positions`] does in the log table.
    pub(super) fn forget_relay_confirmations(&mut self) {
        self.unconfirmed_after.clear();
        for log in self.logs.values_mut() {
            log.forget_relay_confirmations();
        }
    }

    fn frames(&self, sql: &str, space: SpaceId) -> Result<Vec<Change>, Error> {
        let mut statement = self.conn.prepare(sql)?;
        let mut rows = statement.query([space.0])?;
        let mut changes = Vec::new();
        while let Some(row) = rows.next()? {
            let frame: Vec<u8> = row.get(0)?;
            changes.push(
                Change::decode(&frame).map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_FRAME))?,
            );
        }
        Ok(changes)
    }
}

/// The unconfirmed changes of a space `?1` after the local position `?2`
/// and up to `?3`, at most `?4`, in local order. It walks the table from
/// `?2` in its own order: through the `(space_id, change_id)` index SQLite
/// would look up every row of the space at a random place and sort them,
/// at a cost that grows with the log (NOC-819).
const UNCONFIRMED_BETWEEN: &str = "SELECT local_position, frame FROM log NOT INDEXED
     WHERE local_position > ?2 AND local_position <= ?3 AND space_id = ?1
     AND relay_position IS NULL AND relay_refusal IS NULL
     ORDER BY local_position LIMIT ?4";

/// The local position of the newest change of the space `?1`.
const LAST_LOCAL_POSITION: &str = "SELECT MAX(local_position) FROM log WHERE space_id = ?1";

/// The local position of the newest change the log holds, of any space.
const NEWEST_LOCAL_POSITION: &str = "SELECT MAX(local_position) FROM log";

/// The highest position `c` such that `positions` holds every position
/// from 1 to `c`, in any order and with repeats. `c` cannot exceed the
/// number of positions, so a table of that size finds it in linear time.
fn cursor(positions: &[u64]) -> u64 {
    let mut held = vec![false; positions.len() + 1];
    for &position in positions {
        if let Some(slot) = usize::try_from(position).ok().and_then(|p| held.get_mut(p)) {
            *slot = true;
        }
    }
    held.iter()
        .skip(1)
        .position(|held| !held)
        .unwrap_or(positions.len()) as u64
}

/// The `meta` key of the relay epoch, as 32 lowercase hex digits.
pub(super) const RELAY_EPOCH: &str = "relay_epoch";

#[cfg(test)]
mod tests {
    // On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test]
    // functions; this routes #[test] there (NOC-10).
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen_test::wasm_bindgen_test as test;

    use rusqlite::types::Null;
    use rusqlite::{Connection, params_from_iter};

    use super::{NEWEST_LOCAL_POSITION, UNCONFIRMED_BETWEEN};

    /// How SQLite runs `sql` on the view's fixed tables.
    fn plan(sql: &str) -> String {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(super::schema::FIXED).unwrap();
        let mut statement = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let unbound = vec![Null; statement.parameter_count()];
        let details: Vec<String> = statement
            .query_map(params_from_iter(unbound), |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        details.join("; ")
    }

    // A push reads the rows from where it starts, in the log's own order:
    // through the `(space_id, change_id)` index it would look up every row
    // of the space at a random place and sort them, at a cost that grows
    // with the log (NOC-819).
    #[test]
    fn a_push_reads_the_log_in_its_own_order_from_where_it_starts() {
        assert_eq!(
            plan(UNCONFIRMED_BETWEEN),
            "SEARCH log USING INTEGER PRIMARY KEY (rowid>? AND rowid<?)"
        );
    }

    // Where a push ends is the log's last row, found without walking the
    // space's rows (NOC-819).
    #[test]
    fn where_a_push_ends_is_found_without_walking_the_space() {
        assert_eq!(plan(NEWEST_LOCAL_POSITION), "SEARCH log");
    }
}
