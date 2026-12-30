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

/// What the view marks as seen while it reads: SQLite counts data
/// versions up from 1, so none is ever this.
const UNSEEN: i64 = i64::MIN;

impl View {
    /// Brings the logs up to the `log` table when another connection
    /// committed to the view's file since the view last looked, and says
    /// whether it did. When no other connection committed, it reads only
    /// SQLite's data version. Otherwise, outside a transaction, it reads in
    /// one of its own, so that the data version and the rows it stands for
    /// are one snapshot; a reader in WAL mode waits for no writer. Rows the logs
    /// hold already are not decoded again ([`log_table::catch_up`]). The
    /// kept rich-text fields and the touched objects follow the logs, as
    /// after [`View::roll_back_batch`]; what the new changes teach the
    /// caller's checks is the caller's to read again from the logs, which
    /// [`View::reloads`] counts.
    pub fn read_changes_from_elsewhere(&mut self) -> Result<bool, Error> {
        if !self.conn.is_autocommit() {
            return self.catch_up_in_transaction();
        }
        // Most looks find nothing new, and read only the data version.
        let version: i64 = self
            .conn
            .query_row("PRAGMA data_version", [], |row| row.get(0))?;
        if self.changes_seen_at == Some(version) {
            return Ok(false);
        }
        self.conn.execute_batch("BEGIN DEFERRED")?;
        let caught_up = self.catch_up_in_transaction();
        let ended = if caught_up.is_ok() {
            self.conn.execute_batch("COMMIT")
        } else {
            self.conn.execute_batch("ROLLBACK")
        };
        let caught_up = caught_up?;
        ended?;
        Ok(caught_up)
    }

    fn catch_up_in_transaction(&mut self) -> Result<bool, Error> {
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
        // A look that fails part way leaves logs between two states: no
        // data version matches this mark, so the next look reads again.
        self.changes_seen_at = Some(UNSEEN);
        if !log_table::catch_up(&self.conn, &mut self.logs)? {
            self.logs = log_table::load(&self.conn)?;
        }
        // The logs just read hold the relay's answers too.
        self.answers_seen_at = Some(version);
        self.epoch_seen = self.relay_epoch()?;
        self.changes_seen_at = Some(version);
        self.reloads += 1;
        Ok(true)
    }

    /// Whether a batch ([`View::begin_batch`]) or a transaction is open
    /// on the view: the write lock is held until it ends.
    pub fn in_batch(&self) -> bool {
        !self.conn.is_autocommit()
    }

    /// How often the view loaded its logs again because another
    /// connection committed ([`View::read_changes_from_elsewhere`]). A
    /// caller that keeps what it reads from the logs, such as a space's
    /// membership, reads it again when the count moved.
    pub fn reloads(&self) -> u64 {
        self.reloads
    }
}
