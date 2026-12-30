//! The changes that another connection to the view's file committed
//! (NOC-1080). Two handles of one database, in one process or in two,
//! each hold a view with its own log in memory, which the view loads when
//! it opens. The member's next change takes its author sequence, its heads
//! and the highest clock from that log, so a view that did not see the
//! other handle's changes would write its next change under a sequence the
//! other one already took: an equivocation (RFC 0002, "Author and author
//! sequence"). SQLite's data version changes when another connection
//! commits, never for the connection's own commits, so a view that sees it
//! changed loads its logs again from the `log` table, as after a batch
//! that rolled back.
//!
//! [`View::begin_batch`] looks once it holds the write lock, so that what
//! the batch takes from the logs is what the file holds until it commits.

use super::{Error, View, log_table};

impl View {
    /// Loads the logs again from the `log` table when another connection
    /// committed to the view's file since the view last looked, and says
    /// whether it did. When no other connection committed, it reads only
    /// SQLite's data version. The kept rich-text fields and the touched
    /// objects follow the logs, as after [`View::roll_back_batch`]; what
    /// the new changes teach the caller's checks is the caller's to read
    /// again from the logs, which [`View::reloads`] counts.
    pub fn read_changes_from_elsewhere(&mut self) -> Result<bool, Error> {
        let version: i64 = self
            .conn
            .query_row("PRAGMA data_version", [], |row| row.get(0))?;
        match self.changes_seen_at {
            Some(seen) if seen != version => {}
            _ => {
                self.changes_seen_at = Some(version);
                return Ok(false);
            }
        }
        self.kept.clear();
        self.touched.clear();
        self.logs = log_table::load(&self.conn)?;
        // The logs just read hold the relay's answers too.
        self.answers_seen_at = Some(version);
        self.epoch_seen = self.relay_epoch()?;
        self.changes_seen_at = Some(version);
        self.reloads += 1;
        Ok(true)
    }

    /// Takes the write lock for the member's next changes, as a batch
    /// ([`View::begin_batch`]) that [`View::end_claim`] commits, after
    /// reading what other connections committed. Inside a batch or a
    /// transaction already, it opens nothing: the outer one holds the lock
    /// and read them when it began.
    pub fn claim(&mut self) -> Result<(), Error> {
        if self.begin_batch()? {
            self.claimed = true;
        }
        Ok(())
    }

    /// Commits the batch [`View::claim`] opened, if it opened one; when the
    /// commit fails, the batch is rolled back, as [`View::end_batch`] does.
    pub fn end_claim(&mut self) -> Result<(), Error> {
        if std::mem::take(&mut self.claimed) {
            self.end_batch()?;
        }
        Ok(())
    }

    /// How often the view loaded its logs again because another
    /// connection committed ([`View::read_changes_from_elsewhere`]). A
    /// caller that keeps what it reads from the logs, such as a space's
    /// membership, reads it again when the count moved.
    pub fn reloads(&self) -> u64 {
        self.reloads
    }
}
