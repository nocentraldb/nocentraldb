//! The lock of a database's store of stored files,
//! `<database file>-files.lock` (RFC 0022, "On a member"; NOC-853): every
//! process that holds the database open holds it shared, and a process
//! cleans up what a crash left only while it holds the lock exclusively.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

/// The lock of one database's store, as this process holds it.
pub(crate) struct StoreLock {
    file: File,
    alone: bool,
}

impl StoreLock {
    /// Takes the lock of the store of `database`: exclusively when no
    /// other process holds it, and then [`alone`](Self::alone) says this
    /// process may clean up; shared otherwise, waiting while another
    /// process cleans up. A lock that cannot be taken fails, so that no
    /// process holds the database open without the lock.
    pub(crate) fn take(database: &Path) -> io::Result<StoreLock> {
        let mut name = database.as_os_str().to_owned();
        name.push("-files.lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(PathBuf::from(name))?;
        let alone = match file.try_lock() {
            Ok(()) => true,
            Err(TryLockError::WouldBlock) => {
                file.lock_shared()?;
                false
            }
            Err(TryLockError::Error(error)) => return Err(error),
        };
        Ok(StoreLock { file, alone })
    }

    /// Whether this process holds the lock exclusively and may clean up.
    pub(crate) fn alone(&self) -> bool {
        self.alone
    }

    /// Ends the clean-up: holds the lock shared, like every other process
    /// that opens the database, waiting while another process cleans up.
    pub(crate) fn share(&mut self) -> io::Result<()> {
        if self.alone {
            self.file.unlock()?;
            self.file.lock_shared()?;
            self.alone = false;
        }
        Ok(())
    }
}

/// The lock of one download of a stored file, `<file>.part.lock` beside
/// its `.part` (pm, 2026-12-21, NOC-853): only the process, and the store,
/// that holds it downloads into the `.part`; another finds the download
/// running and waits.
pub(crate) struct PartLock(#[allow(dead_code)] File);

impl PartLock {
    /// The lock of the download of the file `id` of `space` in the store of
    /// `database`, or `None` while another holds it.
    pub(crate) fn take(
        database: &Path,
        space: ncdb_core::ids::SpaceId,
        id: ncdb_core::sealed_file::FileId,
    ) -> io::Result<Option<PartLock>> {
        let files = ncdb_core::file_store::layout::directory(database);
        let mut path = files.join(ncdb_core::file_store::layout::part(space, id));
        path.as_mut_os_string().push(".lock");
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(PartLock(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PartLock;

    #[test]
    fn one_download_of_a_file_at_a_time_across_processes() {
        let dir = std::env::temp_dir().join(format!("ncdb-part-lock-{}", std::process::id()));
        let database = dir.join("nocentraldb.sqlite");
        let space = ncdb_core::ids::SpaceId([0x05; 16]);
        let id = ncdb_core::sealed_file::FileId([0x1d; 32]);
        let first = PartLock::take(&database, space, id).unwrap();
        assert!(first.is_some(), "the first download takes the lock");
        // Another process, or another store of this one, finds it taken.
        assert!(PartLock::take(&database, space, id).unwrap().is_none());
        drop(first);
        assert!(PartLock::take(&database, space, id).unwrap().is_some());
        let _ = std::fs::remove_dir_all(dir);
    }
}
