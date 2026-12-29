//! A browser's store of stored files on OPFS (NOC-853): not built yet.

use std::io;

use ncdb_core::file_store::Storage;

fn not_built() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "stored files on OPFS are not built yet",
    )
}

#[derive(Clone)]
pub(crate) struct Opfs;

pub(crate) struct Lease;

impl Opfs {
    pub(crate) async fn open(_name: &str) -> io::Result<Opfs> {
        Ok(Opfs)
    }
    pub(crate) fn storage(&self) -> OpfsStorage {
        OpfsStorage
    }
    pub(crate) async fn prepare(&self, _names: &[String]) -> io::Result<Lease> {
        Err(not_built())
    }
    pub(crate) async fn settle(&self) -> io::Result<()> {
        Err(not_built())
    }
    pub(crate) async fn list(&self) -> io::Result<Vec<String>> {
        Err(not_built())
    }
}

pub(crate) struct OpfsStorage;

impl Storage for OpfsStorage {
    fn size(&self, _: &str) -> io::Result<Option<u64>> {
        Err(not_built())
    }
    fn read(&self, _: &str, _: u64, _: &mut [u8]) -> io::Result<usize> {
        Err(not_built())
    }
    fn append(&mut self, _: &str, _: &[u8]) -> io::Result<()> {
        Err(not_built())
    }
    fn truncate(&mut self, _: &str, _: u64) -> io::Result<()> {
        Err(not_built())
    }
    fn rename(&mut self, _: &str, _: &str) -> io::Result<()> {
        Err(not_built())
    }
    fn remove(&mut self, _: &str) -> io::Result<()> {
        Err(not_built())
    }
    fn list(&self) -> io::Result<Vec<String>> {
        Err(not_built())
    }
}
