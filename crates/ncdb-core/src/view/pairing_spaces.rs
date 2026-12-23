//! The spaces, each with its role, that the person chose for an agent this
//! device answers through the pairing mailbox (RFC 0010, "Pairing the same
//! member again"; NOC-925, NOC-929, NOC-1004). The device keeps them beside
//! the record of its challenge (`super::pairing_challenges`) before it
//! sends the answer, so that the add it owes the agent, tried again on the
//! next open and the next connection, adds it to the spaces the person
//! chose, each with its role.
//!
//! The table `pairing_spaces` holds one row per chosen space: `request_id`,
//! the request's 16 bytes at the relay; `position`, the space's place in
//! the order the person gave, from 0; `space_id`, the space's 16 bytes; and
//! `role`, the role's number as a membership entry carries it (RFC 0008,
//! "Membership entry"). A space id and a role are no secret.
//!
//! Like `pairing_challenges`, it lives in the member's SQLite file beside
//! the view but is no part of it: no fold computes it, so neither folding
//! the log again nor a rebuild touches it. A database from before the
//! table gains it, empty, the next time it opens (`CREATE TABLE IF NOT
//! EXISTS`), and a core that does not know it ignores it, so the view
//! format version stays as it is. Its rows go with the challenge's: when
//! the device forgets the record, or the record lapses unanswered.

use rusqlite::params;

use super::{Error, View};
use crate::membership::Role;
use crate::texts;

/// A space chosen for an agent, by its id, with the role the agent gets
/// there.
pub type PairingSpace = ([u8; 16], Role);

fn corrupt() -> Error {
    Error::Corrupt(texts::UNREADABLE_PAIRING_CHALLENGE)
}

impl View {
    /// Keeps `spaces`, in their order, as the spaces chosen for the agent
    /// of the request `id`, in place of any kept for it before.
    pub fn keep_pairing_spaces(
        &mut self,
        id: [u8; 16],
        spaces: &[PairingSpace],
    ) -> Result<(), Error> {
        let tx = super::write::begin(&mut self.conn)?;
        tx.execute("DELETE FROM pairing_spaces WHERE request_id = ?1", [id])?;
        for (position, (space, role)) in spaces.iter().enumerate() {
            let position = i64::try_from(position).map_err(|_| corrupt())?;
            let role = i64::try_from(role.number()).map_err(|_| corrupt())?;
            tx.execute(
                "INSERT INTO pairing_spaces (request_id, position, space_id, role)
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, position, space, role],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The spaces kept for the agent of the request `id`, in the order the
    /// person gave them; none when none are kept. A row whose space id or
    /// role does not read reads as a corrupt view.
    pub fn pairing_spaces(&self, id: [u8; 16]) -> Result<Vec<PairingSpace>, Error> {
        let mut statement = self.conn.prepare(
            "SELECT space_id, role FROM pairing_spaces WHERE request_id = ?1 ORDER BY position",
        )?;
        let rows = statement.query_map([id], |row| {
            Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut spaces = Vec::new();
        for row in rows {
            let (space, role) = row?;
            let space = <[u8; 16]>::try_from(space).map_err(|_| corrupt())?;
            let role = u64::try_from(role)
                .ok()
                .and_then(Role::from_number)
                .ok_or_else(corrupt)?;
            spaces.push((space, role));
        }
        Ok(spaces)
    }
}
