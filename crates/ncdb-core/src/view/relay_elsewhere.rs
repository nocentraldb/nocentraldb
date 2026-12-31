//! The relay's answers that another connection to the view's file
//! committed (NOC-913). Two handles of one database in one process, or in
//! two, each hold a view with its own log in memory. When one of them
//! syncs, it records the relay's confirmations and refusals in the `log`
//! table, and the other's log would keep counting those changes as
//! unconfirmed. SQLite's data version changes when another connection
//! commits, so a view that sees it changed reads the answers again for
//! the changes its log still waits on. When the other connection kept a
//! new relay epoch, it forgot every relay position first (NOC-915), so the
//! view forgets its confirmations too and reads the answers of the new
//! epoch for every change.

use rusqlite::{OptionalExtension, params};

use super::{Error, View};
use crate::log::RelayRefusal;

impl View {
    /// SQLite's data version when the view last read the relay's answers
    /// that another connection committed; `None` before it first looked.
    /// It changes whenever another connection committed since.
    pub fn answers_seen_at(&self) -> Option<i64> {
        self.answers_seen_at
    }

    /// Reads the relay's confirmations and refusals that another
    /// connection committed to the view's file since the view last
    /// looked, for the changes its log holds as unconfirmed, and counts
    /// them as [`View::confirm`] and [`View::refuse`] would. When the
    /// other connection kept a new relay epoch, every change counts as
    /// unconfirmed first, as [`View::forget_relay_positions`] counts them.
    /// When no other connection committed, it reads only SQLite's data
    /// version.
    pub fn read_answers_from_elsewhere(&mut self) -> Result<(), Error> {
        let version: i64 = self
            .conn
            .query_row("PRAGMA data_version", [], |row| row.get(0))?;
        if self.answers_seen_at == Some(version) {
            return Ok(());
        }
        let epoch = self.relay_epoch()?;
        if epoch != self.epoch_seen {
            self.forget_relay_confirmations();
            self.epoch_seen = epoch;
        }
        let mut statement = self.conn.prepare(
            "SELECT relay_position IS NOT NULL, relay_refusal FROM log
             WHERE space_id = ?1 AND change_id = ?2",
        )?;
        for (space, log) in &mut self.logs {
            for id in log.unanswered() {
                let answer: Option<(bool, Option<String>)> = statement
                    .query_row(params![space.0, id.0], |row| Ok((row.get(0)?, row.get(1)?)))
                    .optional()?;
                // As the log reads a change's answers when the view opens.
                let Some((confirmed, refusal)) = answer else {
                    continue;
                };
                if let Some(refusal) = refusal {
                    log.record_relay_refusal(id, RelayRefusal(refusal));
                }
                if confirmed {
                    log.record_relay_confirmation(id);
                }
            }
        }
        self.answers_seen_at = Some(version);
        Ok(())
    }
}
