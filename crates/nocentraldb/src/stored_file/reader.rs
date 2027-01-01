//! Reading a local stored file (RFC 0022, "What a member sees before the
//! bytes arrive"; pm, 2026-12-21, NOC-853): the reader reads the file
//! chunk by chunk, checks each chunk before it hands out its bytes, and
//! holds the database only to read each chunk from the store.

use std::io::Cursor;
use std::sync::Weak;

use ncdb_core::file_download::Download;
use ncdb_core::file_store::layout;

use super::*;
use crate::handle::{Open, Shared};

/// How many sealed bytes the reader takes from the store at a time.
const CHUNK: usize = 64 * 1024;

/// The bytes of a local stored file, from [`SpaceFiles::reader`], checked
/// chunk by chunk as they are read. A chunk that does not open with the
/// file's reference fails the read with [`io::ErrorKind::InvalidData`]; the
/// first chunk is checked before the reader is returned. The reader does
/// not keep the database open: once its last [`Db`] is dropped, the next
/// read fails with [`io::ErrorKind::NotConnected`].
pub struct FileReader {
    db: Weak<Open>,
    name: String,
    /// The next sealed byte to read, and the sealed size.
    offset: u64,
    sealed: u64,
    download: Option<Download>,
    ready: Cursor<Zeroizing<Vec<u8>>>,
    /// Keeps the file's handle open in a browser while the reader lives.
    _prepared: super::Prepared,
}

impl fmt::Debug for FileReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileReader")
            .field("offset", &self.offset)
            .field("sealed", &self.sealed)
            .finish_non_exhaustive()
    }
}

impl FileReader {
    /// A reader of `file` of `space`, which the store holds whole, with
    /// `sealed` bytes, its first chunk checked.
    pub(super) fn new(
        shared: Shared,
        space: ncdb_core::ids::SpaceId,
        file: &File,
        sealed: u64,
        prepared: super::Prepared,
    ) -> Result<FileReader, Error> {
        let reference = file.reference();
        let download = Download::new(&reference.key, reference.id, reference.size)
            .map_err(|damaged| store_error(StoreError::Damaged(damaged)))?;
        let mut reader = FileReader {
            db: std::sync::Arc::downgrade(&shared),
            name: layout::file(space, file.file_id),
            offset: 0,
            sealed,
            download: Some(download),
            ready: Cursor::new(Zeroizing::new(Vec::new())),
            _prepared: prepared,
        };
        reader.fill().map_err(|error| match error.kind() {
            io::ErrorKind::InvalidData => Error::new(ErrorCode::FileDamaged, error.to_string()),
            _ => Error::new(super::io_code(&error), error.to_string()),
        })?;
        Ok(reader)
    }

    /// Reads and checks sealed bytes until a chunk is released or the file
    /// ends.
    fn fill(&mut self) -> io::Result<()> {
        while self.ready.position() >= self.ready.get_ref().len() as u64 {
            let Some(download) = self.download.as_mut() else {
                return Ok(());
            };
            if self.offset >= self.sealed {
                let download = self.download.take().expect("a download runs");
                return download.finish().map_err(damaged);
            }
            let want = usize::try_from(self.sealed - self.offset)
                .unwrap_or(usize::MAX)
                .min(CHUNK);
            let mut sealed = vec![0; want];
            let read = {
                let shared = self
                    .db
                    .upgrade()
                    .ok_or_else(|| io::Error::from(io::ErrorKind::NotConnected))?;
                let inner = lock(&shared);
                let store = inner
                    .files
                    .as_ref()
                    .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
                store.storage().read(&self.name, self.offset, &mut sealed)?
            };
            if read == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
            self.offset += read as u64;
            let verified = download
                .push(&sealed[..read])
                .map_err(|stopped| damaged(stopped.damaged))?;
            self.ready = Cursor::new(verified.file);
        }
        Ok(())
    }
}

/// A chunk that does not open, as a read fails with it.
fn damaged(damaged: ncdb_core::sealed_file::Damaged) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, damaged.to_string())
}

impl Read for FileReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.fill()?;
        self.ready.read(buf)
    }
}
