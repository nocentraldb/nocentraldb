//! [`OpfsStorage`]: the core's synchronous storage over the handles and
//! bytes [`Opfs::prepare`] prepared.

use std::io;

use ncdb_core::file_store::Storage;
use web_sys::FileSystemReadWriteOptions;

use super::*;

/// The storage the core's store works on: the handles and bytes of the
/// names [`Opfs::prepare`] prepared.
pub(crate) struct OpfsStorage(pub(super) Opfs);

impl Storage for OpfsStorage {
    fn size(&self, name: &str) -> io::Result<Option<u64>> {
        let shared = self.0.state();
        let state = shared.borrow();
        let entry = state.entry(name)?;
        if let Some(bytes) = &entry.created {
            return Ok(Some(bytes.len() as u64));
        }
        if let Some(len) = entry.moved {
            return Ok(Some(len));
        }
        match &entry.file {
            Some((_, handle)) => Ok(Some(handle.get_size().map_err(js_error)? as u64)),
            None => Ok(None),
        }
    }

    fn read(&self, name: &str, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let shared = self.0.state();
        let state = shared.borrow();
        let entry = state.entry(name)?;
        if let Some(bytes) = &entry.created {
            let start = (offset as usize).min(bytes.len());
            let read = (bytes.len() - start).min(buf.len());
            buf[..read].copy_from_slice(&bytes[start..start + read]);
            return Ok(read);
        }
        let (_, handle) = entry
            .file
            .as_ref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let at = FileSystemReadWriteOptions::new();
        at.set_at(offset as f64);
        Ok(handle
            .read_with_u8_array_and_options(buf, &at)
            .map_err(js_error)? as usize)
    }

    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let shared = self.0.state();
        let mut state = shared.borrow_mut();
        let entry = state.entry_mut(name)?;
        if let Some((_, handle)) = &entry.file {
            let at = FileSystemReadWriteOptions::new();
            at.set_at(handle.get_size().map_err(js_error)?);
            let written = handle
                .write_with_u8_array_and_options(bytes, &at)
                .map_err(js_error)? as usize;
            if written != bytes.len() {
                return Err(io::Error::from(io::ErrorKind::QuotaExceeded));
            }
            return Ok(());
        }
        Rc::make_mut(entry.created.get_or_insert_with(Default::default)).extend_from_slice(bytes);
        Ok(())
    }

    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        let shared = self.0.state();
        let mut state = shared.borrow_mut();
        let entry = state.entry_mut(name)?;
        if let Some(bytes) = &mut entry.created {
            Rc::make_mut(bytes).truncate(len as usize);
            return Ok(());
        }
        match &entry.file {
            Some((_, handle)) => handle.truncate_with_f64(len as f64).map_err(js_error),
            None => Err(io::Error::from(io::ErrorKind::NotFound)),
        }
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        let shared = self.0.state();
        let mut state = shared.borrow_mut();
        let id = *state.names.get(from).ok_or_else(|| not_prepared(from))?;
        let entry = state
            .entries
            .get_mut(&id)
            .filter(|entry| entry.exists())
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        // What `from` holds is durable before it takes the new name, as
        // the store's contract asks (natively `sync_all`).
        if let Some((_, handle)) = &entry.file {
            handle.flush().map_err(js_error)?;
        }
        // A rename needs the file closed: settling moves it and opens it
        // again under its new name. A file still in memory just takes it.
        let file = match entry.file.take() {
            Some((file, handle)) => {
                entry.moved = Some(handle.get_size().map_err(js_error)? as u64);
                handle.close();
                Some(file)
            }
            None => None,
        };
        // A move onto a name that holds a file replaces it, which is
        // harmless: a stored file's name is the hash of its content.
        if let Some(old) = state.names.remove(to)
            && let Some(entry) = state.entries.remove(&old)
            && let Some((_, handle)) = entry.file
        {
            handle.close();
        }
        state.names.remove(from);
        state.names.insert(to.to_owned(), id);
        // The old name now stands for an absent file, until the move is
        // settled. `create` cannot reach it meanwhile: only an add creates
        // under a fresh name, and a download of a file renamed to its name
        // is refused, as the store holds it whole.
        let left = state.entry_or_new(from);
        if let Some(file) = file {
            state.next += 1;
            let seq = state.next;
            state.ops.push(Op::Rename {
                seq,
                entry: id,
                left,
                to: to.to_owned(),
                file,
            });
        }
        Ok(())
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        let shared = self.0.state();
        let mut state = shared.borrow_mut();
        let id = *state.names.get(name).ok_or_else(|| not_prepared(name))?;
        let file = state.entries.get_mut(&id).and_then(|entry| {
            entry.created = None;
            entry.moved = None;
            entry.file.take().map(|(file, handle)| {
                handle.close();
                file
            })
        });
        state.next += 1;
        let seq = state.next;
        state.ops.push(Op::Remove {
            seq,
            entry: id,
            name: name.to_owned(),
            file,
        });
        Ok(())
    }

    fn list(&self) -> io::Result<Vec<String>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            crate::texts::error::OPFS_LISTED_LATER,
        ))
    }
}

/// A rename or remove a call recorded, with the entry and the file it
/// acts on; a rename also with the entry its old name names until it
/// settles, an absent one.
#[derive(Clone)]
pub(super) enum Op {
    Rename {
        seq: u64,
        entry: u64,
        left: u64,
        to: String,
        file: FileSystemFileHandle,
    },
    Remove {
        seq: u64,
        entry: u64,
        name: String,
        file: Option<FileSystemFileHandle>,
    },
}

impl Op {
    pub(super) fn entry(&self) -> u64 {
        match self {
            Op::Rename { entry, .. } | Op::Remove { entry, .. } => *entry,
        }
    }

    /// Which op this is, among every op the store recorded.
    pub(super) fn seq(&self) -> u64 {
        match self {
            Op::Rename { seq, .. } | Op::Remove { seq, .. } => *seq,
        }
    }

    /// The entries the op keeps until it ends: while a file still lies
    /// under its old name, that name reads as absent and opens nothing.
    pub(super) fn pins(&self) -> Vec<u64> {
        match self {
            Op::Rename { entry, left, .. } => vec![*entry, *left],
            Op::Remove { entry, .. } => vec![*entry],
        }
    }
}
