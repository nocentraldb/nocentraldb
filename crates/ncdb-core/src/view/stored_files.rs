//! The stored files this device holds (RFC 0022, "On a member"; pm,
//! 2026-12-17, NOC-953).
//!
//! The table `stored_files` holds one row per space and file whose sealed
//! bytes the member's file store holds whole: `space_id`, `file_id`,
//! `sealed_size`, `committed`, 1 once the relay committed the file or
//! answered that it holds it, and `last_opened`, when this device last
//! opened it, in milliseconds since the Unix epoch, `NULL` until then, and
//! `unset`, 1 from `space.files.add` on this device until a write sets the
//! file (NOC-853), so that every handle of the database, and an open after
//! a crash, knows which files no write names; and, only while the file is
//! unset, its `reference`, which holds its key, and `added_at`, when it was
//! added (NOC-1075), so that another session, or a core that took a
//! browser's database over, finds the file a page added, and a browser
//! deletes it 24 hours after it was added. The write that sets the file
//! clears both, so a personal file's key does not stay where a shred
//! cannot reach it.
//! `space.files.info` reads the last opening, `db.files.localSize` the
//! sizes, and the SDK uploads the files the relay has not committed. When
//! a file was last opened never leaves the device.
//!
//! Like `shreds_held`, it lives in the member's SQLite file beside the view
//! but is no part of it: no fold computes it, so neither folding the log
//! again nor a rebuild touches it. A database from before the table gains
//! it, empty, the next time it opens (`CREATE TABLE IF NOT EXISTS`), and a
//! core that does not know it ignores it, so the view format version stays
//! as it is.

use rusqlite::{OptionalExtension, params};

use super::{Error, View};
use crate::ids::SpaceId;
use crate::sealed_file::FileId;
use crate::texts;

/// What this device records of one stored file it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredFileRecord {
    /// The length of its sealed bytes.
    pub sealed_size: u64,
    /// Whether the relay committed it, or answered that it holds it.
    pub committed: bool,
    /// When this device last opened it, in milliseconds since the Unix
    /// epoch; `None` until it does.
    pub last_opened: Option<u64>,
}

/// `n` as SQLite's integer, or the database is corrupt.
fn integer(n: u64) -> Result<i64, Error> {
    i64::try_from(n).map_err(|_| Error::Corrupt(texts::UNREADABLE_STORED_FILE))
}

/// SQLite's integer as `u64`, or the database is corrupt.
fn unsigned(n: i64) -> Result<u64, Error> {
    u64::try_from(n).map_err(|_| Error::Corrupt(texts::UNREADABLE_STORED_FILE))
}

impl View {
    /// Notes that the member's file store holds the stored file `id` of
    /// `space` whole, `sealed_size` sealed bytes, not yet committed. A file
    /// noted before keeps its record. Says whether it wrote a new row.
    pub fn note_stored_file(
        &mut self,
        space: SpaceId,
        id: FileId,
        sealed_size: u64,
    ) -> Result<bool, Error> {
        self.note_stored_file_as(space, id, sealed_size, false)
    }

    /// [`View::note_stored_file`] with whether the relay committed the file,
    /// written in the same statement as the row. Says whether it wrote a new
    /// row; a file noted before keeps its record.
    pub fn note_stored_file_as(
        &mut self,
        space: SpaceId,
        id: FileId,
        sealed_size: u64,
        committed: bool,
    ) -> Result<bool, Error> {
        let written = self.conn.execute(
            "INSERT INTO stored_files (space_id, file_id, sealed_size, committed)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (space_id, file_id) DO NOTHING",
            params![space.0, id.0, integer(sealed_size)?, committed],
        )?;
        Ok(written == 1)
    }

    /// Notes that `space.files.add` sealed the stored file `id` of `space`
    /// on this device, `sealed_size` sealed bytes, not yet committed and
    /// set by no write. A file noted before keeps its record. Says whether
    /// it wrote a new row.
    pub fn note_stored_file_added(
        &mut self,
        space: SpaceId,
        id: FileId,
        sealed_size: u64,
    ) -> Result<bool, Error> {
        let written = self.conn.execute(
            "INSERT INTO stored_files (space_id, file_id, sealed_size, committed, unset)
             VALUES (?1, ?2, ?3, 0, 1)
             ON CONFLICT (space_id, file_id) DO NOTHING",
            params![space.0, id.0, integer(sealed_size)?],
        )?;
        Ok(written == 1)
    }

    /// Notes that a write set the stored file, and forgets its reference
    /// and when it was added.
    pub fn note_stored_file_set(&mut self, space: SpaceId, id: FileId) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE stored_files SET unset = 0, reference = NULL, added_at = NULL
             WHERE space_id = ?1 AND file_id = ?2",
            params![space.0, id.0],
        )?;
        Ok(())
    }

    /// Keeps the encoded `reference` of the stored file, which holds its
    /// key, and `added_at`, in milliseconds since the Unix epoch, while no
    /// write has set it; a file that is not unset keeps none.
    pub fn note_stored_file_reference(
        &mut self,
        space: SpaceId,
        id: FileId,
        reference: &[u8],
        added_at: u64,
    ) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE stored_files SET reference = ?3, added_at = ?4
             WHERE space_id = ?1 AND file_id = ?2 AND unset = 1",
            params![space.0, id.0, reference, integer(added_at)?],
        )?;
        Ok(())
    }

    /// The encoded reference of the stored file of `space` that this
    /// device added and no write set yet, when it keeps one.
    pub fn unset_stored_file_reference(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> Result<Option<Vec<u8>>, Error> {
        let reference: Option<Option<Vec<u8>>> = self
            .conn
            .query_row(
                "SELECT reference FROM stored_files
                 WHERE space_id = ?1 AND file_id = ?2 AND unset = 1",
                params![space.0, id.0],
                |row| row.get(0),
            )
            .optional()?;
        Ok(reference.flatten())
    }

    /// Every stored file this device added and no write set yet, with when
    /// it was added, `None` for a file of a version that kept no time.
    pub fn unset_stored_files_added(&self) -> Result<Vec<(SpaceId, FileId, Option<u64>)>, Error> {
        let mut statement = self.conn.prepare(
            "SELECT space_id, file_id, added_at FROM stored_files
             WHERE unset = 1 ORDER BY space_id, file_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, Vec<u8>>(0)?,
                row.get::<_, Vec<u8>>(1)?,
                row.get::<_, Option<i64>>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (space, id, at) = row?;
            let (Ok(space), Ok(id)) = (<[u8; 16]>::try_from(space), <[u8; 32]>::try_from(id))
            else {
                continue;
            };
            out.push((
                SpaceId(space),
                FileId(id),
                at.and_then(|at| u64::try_from(at).ok()),
            ));
        }
        Ok(out)
    }

    /// Whether `space.files.add` sealed the stored file on this device and
    /// no write set it yet; `false` for a file this device does not hold.
    pub fn stored_file_unset(&self, space: SpaceId, id: FileId) -> Result<bool, Error> {
        let unset: Option<bool> = self
            .conn
            .query_row(
                "SELECT unset FROM stored_files WHERE space_id = ?1 AND file_id = ?2",
                params![space.0, id.0],
                |row| row.get(0),
            )
            .optional()?;
        Ok(unset.unwrap_or(false))
    }

    /// The stored files added on this device that no write set yet, by
    /// space and file id.
    pub fn unset_stored_files(&self) -> Result<Vec<(SpaceId, FileId)>, Error> {
        self.files_where("unset = 1")
    }

    /// Notes that the relay committed the stored file, or answered that it
    /// holds it.
    pub fn note_stored_file_committed(&mut self, space: SpaceId, id: FileId) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE stored_files SET committed = 1 WHERE space_id = ?1 AND file_id = ?2",
            params![space.0, id.0],
        )?;
        Ok(())
    }

    /// Notes that this device opened the stored file at `at`, in
    /// milliseconds since the Unix epoch.
    pub fn note_stored_file_opened(
        &mut self,
        space: SpaceId,
        id: FileId,
        at: u64,
    ) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE stored_files SET last_opened = ?3 WHERE space_id = ?1 AND file_id = ?2",
            params![space.0, id.0, integer(at)?],
        )?;
        Ok(())
    }

    /// The record of the stored file, or `None` when the member's file
    /// store does not hold it.
    pub fn stored_file(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> Result<Option<StoredFileRecord>, Error> {
        let row: Option<(i64, bool, Option<i64>)> = self
            .conn
            .query_row(
                "SELECT sealed_size, committed, last_opened FROM stored_files
                 WHERE space_id = ?1 AND file_id = ?2",
                params![space.0, id.0],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        row.map(|(size, committed, opened)| {
            Ok(StoredFileRecord {
                sealed_size: unsigned(size)?,
                committed,
                last_opened: opened.map(unsigned).transpose()?,
            })
        })
        .transpose()
    }

    /// The stored files the relay has not committed, by space and file id.
    pub fn uncommitted_stored_files(&self) -> Result<Vec<(SpaceId, FileId)>, Error> {
        self.files_where("committed = 0")
    }

    /// The stored files of `space` to upload: a write set them, and the
    /// relay has not committed them (RFC 0022, "Writing"; NOC-853).
    pub fn stored_files_to_upload(&self, space: SpaceId) -> Result<Vec<FileId>, Error> {
        let mut statement = self.conn.prepare(
            "SELECT file_id FROM stored_files
             WHERE space_id = ?1 AND committed = 0 AND unset = 0
             ORDER BY file_id",
        )?;
        let rows =
            statement.query_map(params![space.0.to_vec()], |row| row.get::<_, Vec<u8>>(0))?;
        let mut files = Vec::new();
        for row in rows {
            let id = row?
                .try_into()
                .map_err(|_| Error::Corrupt(texts::UNREADABLE_STORED_FILE))?;
            files.push(FileId(id));
        }
        Ok(files)
    }

    /// The stored files whose row meets `condition`, by space and file id.
    fn files_where(&self, condition: &str) -> Result<Vec<(SpaceId, FileId)>, Error> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT space_id, file_id FROM stored_files WHERE {condition}
             ORDER BY space_id, file_id"
        ))?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?;
        let mut files = Vec::new();
        for row in rows {
            let (space, id) = row?;
            let space = space
                .try_into()
                .map_err(|_| Error::Corrupt(texts::UNREADABLE_STORED_FILE))?;
            let id = id
                .try_into()
                .map_err(|_| Error::Corrupt(texts::UNREADABLE_STORED_FILE))?;
            files.push((SpaceId(space), FileId(id)));
        }
        Ok(files)
    }

    /// The sealed bytes of every stored file the member's file store holds
    /// whole.
    pub fn stored_files_size(&self) -> Result<u64, Error> {
        let size: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(sealed_size), 0) FROM stored_files",
            [],
            |row| row.get(0),
        )?;
        unsigned(size)
    }

    /// Every stored file this device records, by space and file id, with
    /// its sealed size: what the member's file store checks against what it
    /// holds when it opens.
    pub fn stored_file_records(&self) -> Result<Vec<(SpaceId, FileId, u64)>, Error> {
        let mut statement = self.conn.prepare(
            "SELECT space_id, file_id, sealed_size FROM stored_files ORDER BY space_id, file_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, Vec<u8>>(0)?,
                row.get::<_, Vec<u8>>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        let mut records = Vec::new();
        for row in rows {
            let (space, id, size) = row?;
            let space = space
                .try_into()
                .map_err(|_| Error::Corrupt(texts::UNREADABLE_STORED_FILE))?;
            let id = id
                .try_into()
                .map_err(|_| Error::Corrupt(texts::UNREADABLE_STORED_FILE))?;
            records.push((SpaceId(space), FileId(id), unsigned(size)?));
        }
        Ok(records)
    }

    /// Drops the record of a stored file the member's file store does not
    /// hold whole: its row was written before the file took its name, and
    /// the app stopped in between.
    pub fn forget_stored_file(&mut self, space: SpaceId, id: FileId) -> Result<(), Error> {
        self.conn.execute(
            "DELETE FROM stored_files WHERE space_id = ?1 AND file_id = ?2",
            params![space.0, id.0],
        )?;
        Ok(())
    }
}
