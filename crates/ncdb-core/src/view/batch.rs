//! Many receives in one commit (NOC-755). A sync folds a pull page of a
//! space change by change, and each receive is a SQLite transaction of
//! its own; with `synchronous = FULL`, each commit waits for the disk,
//! which in a browser's OPFS costs several milliseconds a change. A batch
//! opens one transaction around the receives, and each receive becomes a
//! savepoint inside it: a receive that fails still rolls back alone, as
//! before, and the receives that passed are committed together when the
//! batch ends. A crash in the middle keeps none of the batch, so the
//! member pulls it again from its cursor, as after a crash between two
//! receives.

use super::*;

impl View {
    /// Opens a batch: the receives until [`View::end_batch`] commit
    /// together. Returns whether this call opened it; inside a batch
    /// already, it opens nothing, and the outer batch commits.
    pub fn begin_batch(&mut self) -> Result<bool, Error> {
        if !self.conn.is_autocommit() {
            return Ok(false);
        }
        super::write::begin_batch(&self.conn)?;
        // Holding the write lock, the batch reads the changes another
        // connection committed before it (NOC-1080).
        if let Err(error) = self.read_changes_from_elsewhere() {
            let _ = self.conn.execute_batch("ROLLBACK");
            return Err(error);
        }
        Ok(true)
    }

    /// Commits the batch [`View::begin_batch`] opened. When the commit
    /// fails, the batch is rolled back, as [`View::roll_back_batch`] does.
    pub fn end_batch(&mut self) -> Result<(), Error> {
        if self.conn.is_autocommit() {
            return Ok(());
        }
        if let Err(error) = self.conn.execute_batch("COMMIT") {
            self.roll_back_batch()?;
            return Err(error.into());
        }
        Ok(())
    }

    /// Rolls back the batch [`View::begin_batch`] opened: nothing of it is
    /// kept, and the logs in memory and the kept rich-text fields follow
    /// the database back. What the batch's receives taught the caller's
    /// checks is the caller's to read again from the log. Outside a batch,
    /// as after a COMMIT that SQLite already rolled back, it only reads
    /// the logs again, which changes nothing that was stored.
    pub fn roll_back_batch(&mut self) -> Result<(), Error> {
        if !self.conn.is_autocommit() {
            // A failed COMMIT may have rolled back already.
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        self.kept.clear();
        self.touched.clear();
        self.logs = log_table::load(&self.conn)?;
        Ok(())
    }
}
