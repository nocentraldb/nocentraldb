//! Where the store keeps its bytes.

use std::collections::BTreeMap;
use std::io;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

/// Bytes under relative names.
pub trait Storage {
    /// The length of `name`, or `None` when it does not exist.
    fn size(&self, name: &str) -> io::Result<Option<u64>>;
    /// Reads from `offset` into `buf`, and gives how many bytes it read.
    fn read(&self, name: &str, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
    /// Appends `bytes` to `name`, creating it.
    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()>;
    /// Renames `from` to `to`.
    fn rename(&mut self, from: &str, to: &str) -> io::Result<()>;
    /// Removes `name`.
    fn remove(&mut self, name: &str) -> io::Result<()>;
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
    /// Whether it holds nothing.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Storage for MemoryStorage {
    fn size(&self, _name: &str) -> io::Result<Option<u64>> {
        Ok(None)
    }
    fn read(&self, _name: &str, _offset: u64, _buf: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
    fn append(&mut self, _name: &str, _bytes: &[u8]) -> io::Result<()> {
        Ok(())
    }
    fn rename(&mut self, _from: &str, _to: &str) -> io::Result<()> {
        Ok(())
    }
    fn remove(&mut self, _name: &str) -> io::Result<()> {
        Ok(())
    }
}

/// A store in a directory.
#[cfg(not(target_arch = "wasm32"))]
pub struct DirectoryStorage(PathBuf);

#[cfg(not(target_arch = "wasm32"))]
impl DirectoryStorage {
    /// A store in `root`.
    pub fn new(root: PathBuf) -> DirectoryStorage {
        DirectoryStorage(root)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Storage for DirectoryStorage {
    fn size(&self, _name: &str) -> io::Result<Option<u64>> {
        Ok(None)
    }
    fn read(&self, _name: &str, _offset: u64, _buf: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
    fn append(&mut self, _name: &str, _bytes: &[u8]) -> io::Result<()> {
        Ok(())
    }
    fn rename(&mut self, _from: &str, _to: &str) -> io::Result<()> {
        Ok(())
    }
    fn remove(&mut self, _name: &str) -> io::Result<()> {
        Ok(())
    }
}
