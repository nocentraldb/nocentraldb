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
/// running and waits. The lock file goes once the file is whole, with
/// `release`, and with the store's clean-up, each time only while the
/// lock is held.
pub(crate) struct PartLock {
    file: File,
    path: PathBuf,
}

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
        PartLock::at(path, true)
    }

    /// The lock at `path`, created if `create` and missing; `None` while
    /// another holds it, or when it is missing and not to be created.
    fn at(path: PathBuf, create: bool) -> io::Result<Option<PartLock>> {
        loop {
            let file = match OpenOptions::new()
                .create(create)
                .truncate(false)
                .write(true)
                .open(&path)
            {
                Ok(file) => file,
                Err(error) if !create && error.kind() == io::ErrorKind::NotFound => {
                    return Ok(None);
                }
                Err(error) => return Err(error),
            };
            match file.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Error(error)) => return Err(error),
            }
            // The holder before may have removed the lock file between
            // its opening here and the lock: a lock on a file no longer
            // under its name locks nothing, so it is taken again.
            if same_file(&file, &path)? {
                return Ok(Some(PartLock { file, path }));
            }
            if !create {
                return Ok(None);
            }
        }
    }

    /// Removes the lock file while the lock is held, and then releases it.
    pub(crate) fn remove(self) -> io::Result<()> {
        let removed = match std::fs::remove_file(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        };
        drop(self.file);
        removed
    }

    /// Removes the lock file of the download of the file `id` of `space`
    /// in the store of `database`, unless a download holds it.
    pub(crate) fn clear(
        database: &Path,
        space: ncdb_core::ids::SpaceId,
        id: ncdb_core::sealed_file::FileId,
    ) -> io::Result<()> {
        let files = ncdb_core::file_store::layout::directory(database);
        let mut path = files.join(ncdb_core::file_store::layout::part(space, id));
        path.as_mut_os_string().push(".lock");
        match PartLock::at(path, false)? {
            Some(lock) => lock.remove(),
            None => Ok(()),
        }
    }

    /// Removes every lock file in the store of `database` that no download
    /// holds, as the store's clean-up does.
    pub(crate) fn clear_all(database: &Path) -> io::Result<()> {
        let files = ncdb_core::file_store::layout::directory(database);
        let spaces = match std::fs::read_dir(files) {
            Ok(spaces) => spaces,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        for space in spaces {
            let space = space?;
            if !space.file_type()?.is_dir() {
                continue;
            }
            for entry in std::fs::read_dir(space.path())? {
                let path = entry?.path();
                let is_lock = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(".part.lock"));
                if is_lock && let Some(lock) = PartLock::at(path, false)? {
                    lock.remove()?;
                }
            }
        }
        Ok(())
    }
}

/// Whether `file` is the file under `path`.
#[cfg(unix)]
fn same_file(file: &File, path: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let held = file.metadata()?;
    match std::fs::metadata(path) {
        Ok(named) => Ok(held.dev() == named.dev() && held.ino() == named.ino()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether `file` is the file under `path`: elsewhere a file that is open
/// is not removed under its holder, so the name still names it.
#[cfg(not(unix))]
fn same_file(_file: &File, path: &Path) -> io::Result<bool> {
    Ok(path.exists())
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
