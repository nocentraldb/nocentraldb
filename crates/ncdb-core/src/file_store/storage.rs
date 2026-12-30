//! Where the member's file store keeps its bytes: under the relative names
//! of [`super::layout`], in a directory natively, in memory for tests and
//! for a database in memory. A browser's private file system comes with
//! the SDKs (RFC 0022, "Follow-up tickets", step 5; NOC-853).

use std::collections::BTreeMap;
use std::io;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

/// Bytes under relative names, whose parts are separated by `/`.
pub trait Storage {
    /// The length of `name`, or `None` when it does not exist.
    fn size(&self, name: &str) -> io::Result<Option<u64>>;
    /// Reads from `offset` into `buf` until it is full or `name` ends, and
    /// gives how many bytes it read.
    fn read(&self, name: &str, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
    /// Appends `bytes` to `name`, creating it when it does not exist.
    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()>;
    /// Cuts `name` back to its first `len` bytes.
    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()>;
    /// Gives `from` the name `to`, once `from` is durable where the storage
    /// can make it so.
    fn rename(&mut self, from: &str, to: &str) -> io::Result<()>;
    /// Removes `name`; a name that does not exist is no error.
    fn remove(&mut self, name: &str) -> io::Result<()>;
    /// Every name it holds.
    fn list(&self) -> io::Result<Vec<String>>;
    /// Writes the bytes of `from` under `to`, which does not exist yet,
    /// reading on until a read gives none: a read may stop short of the
    /// buffer before `from` ends.
    fn copy(&mut self, from: &str, to: &str) -> io::Result<()> {
        let mut buf = vec![0; 1 << 20];
        let mut offset = 0;
        // `to` exists even when `from` is empty.
        self.append(to, &[])?;
        loop {
            let read = self.read(from, offset, &mut buf)?;
            if read == 0 {
                return Ok(());
            }
            self.append(to, &buf[..read])?;
            offset += read as u64;
        }
    }
}

/// A store in memory.
#[derive(Default)]
pub struct MemoryStorage(BTreeMap<String, Vec<u8>>);

impl MemoryStorage {
    /// The bytes under `name`.
    pub fn get(&self, name: &str) -> Option<&Vec<u8>> {
        self.0.get(name)
    }

    /// The bytes under `name`, to change.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut Vec<u8>> {
        self.0.get_mut(name)
    }

    /// Every name it holds, in order.
    pub fn names(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    /// Whether it holds nothing.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

fn not_found() -> io::Error {
    io::Error::from(io::ErrorKind::NotFound)
}

impl Storage for MemoryStorage {
    fn size(&self, name: &str) -> io::Result<Option<u64>> {
        Ok(self.0.get(name).map(|bytes| bytes.len() as u64))
    }

    fn read(&self, name: &str, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let bytes = self.0.get(name).ok_or_else(not_found)?;
        let start = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        let len = buf.len().min(bytes.len() - start);
        buf[..len].copy_from_slice(&bytes[start..start + len]);
        Ok(len)
    }

    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.0
            .entry(name.to_owned())
            .or_default()
            .extend_from_slice(bytes);
        Ok(())
    }

    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        let bytes = self.0.get_mut(name).ok_or_else(not_found)?;
        bytes.truncate(usize::try_from(len).unwrap_or(usize::MAX));
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        let bytes = self.0.remove(from).ok_or_else(not_found)?;
        self.0.insert(to.to_owned(), bytes);
        Ok(())
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        self.0.remove(name);
        Ok(())
    }

    fn list(&self) -> io::Result<Vec<String>> {
        Ok(self.names())
    }
}

/// A store in a directory, natively: `<database file>-files`
/// ([`super::layout::directory`]).
#[cfg(not(target_arch = "wasm32"))]
pub struct DirectoryStorage(PathBuf);

#[cfg(not(target_arch = "wasm32"))]
impl DirectoryStorage {
    /// A store in the directory `root`, created with the first file.
    pub fn new(root: PathBuf) -> DirectoryStorage {
        DirectoryStorage(root)
    }

    fn path(&self, name: &str) -> PathBuf {
        name.split('/')
            .fold(self.0.clone(), |path, part| path.join(part))
    }
}

/// Makes a rename into the directory of `path` durable, where the platform
/// lets a directory be opened; elsewhere the rename stands as the file
/// system keeps it.
#[cfg(not(target_arch = "wasm32"))]
fn sync_directory(path: &std::path::Path) -> io::Result<()> {
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        std::fs::File::open(parent)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
impl Storage for DirectoryStorage {
    fn size(&self, name: &str) -> io::Result<Option<u64>> {
        match std::fs::metadata(self.path(name)) {
            Ok(metadata) => Ok(Some(metadata.len())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn read(&self, name: &str, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = std::fs::File::open(self.path(name))?;
        file.seek(SeekFrom::Start(offset))?;
        let mut read = 0;
        while read < buf.len() {
            match file.read(&mut buf[read..])? {
                0 => break,
                n => read += n,
            }
        }
        Ok(read)
    }

    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write;
        let path = self.path(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?
            .write_all(bytes)
    }

    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(self.path(name))?;
        file.set_len(len)?;
        file.sync_all()
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        let from = self.path(from);
        // Opened for writing: on Windows `sync_all` is `FlushFileBuffers`,
        // which a handle opened only for reading may not call (os error 5).
        std::fs::OpenOptions::new()
            .write(true)
            .open(&from)?
            .sync_all()?;
        let to = self.path(to);
        std::fs::rename(from, &to)?;
        sync_directory(&to)
    }

    /// `std::fs::copy`, which a file system that can shares the bytes
    /// until one copy changes, as APFS and btrfs do.
    fn copy(&mut self, from: &str, to: &str) -> io::Result<()> {
        let to = self.path(to);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(self.path(from), &to).map(|_| ())
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        match std::fs::remove_file(self.path(name)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// The names two levels down, `<space id>/<name>`: the layout has no
    /// other level.
    fn list(&self) -> io::Result<Vec<String>> {
        let spaces = match std::fs::read_dir(&self.0) {
            Ok(spaces) => spaces,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut names = Vec::new();
        for space in spaces {
            let space = space?;
            if !space.file_type()?.is_dir() {
                continue;
            }
            let Some(space_name) = space.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            for file in std::fs::read_dir(space.path())? {
                if let Some(file) = file?.file_name().to_str() {
                    names.push(format!("{space_name}/{file}"));
                }
            }
        }
        names.sort();
        Ok(names)
    }
}
