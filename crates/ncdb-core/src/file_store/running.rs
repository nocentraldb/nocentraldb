//! What a store has in work: the files a download runs for and the files
//! being added, shared by every store of one database and with each
//! download and add, so that each leaves the set when it is dropped. The
//! tidying ([`super::FileStore::tidy`]) never touches a file in work.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use crate::ids::SpaceId;
use crate::sealed_file::FileId;

/// What the stores of one database have in work.
pub(super) type Running = Arc<Mutex<RunningSet>>;

/// Each running download's file, with the token of the download that holds
/// it, so that a download frees only its own place; and the name of each
/// file being added.
#[derive(Default)]
pub(super) struct RunningSet {
    pub(super) next: u64,
    pub(super) files: BTreeMap<(SpaceId, FileId), u64>,
    pub(super) adding: BTreeSet<String>,
}

/// Takes a download's file out of the running set when the download ends,
/// once, and only while the entry is its own.
pub(super) struct RunningGuard {
    pub(super) running: Running,
    pub(super) file: (SpaceId, FileId),
    pub(super) token: u64,
    pub(super) released: bool,
}

impl RunningGuard {
    /// Takes the file out of the running set: the download is over. A guard
    /// that released before, or whose entry another download holds now,
    /// does nothing.
    pub(super) fn release(&mut self) {
        if self.released {
            return;
        }
        self.released = true;
        if let Ok(mut running) = self.running.lock()
            && running.files.get(&self.file) == Some(&self.token)
        {
            running.files.remove(&self.file);
        }
    }
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.release();
    }
}

/// Keeps the name of a file being added in the running set while its add
/// lives.
pub(super) struct AddGuard {
    running: Running,
    name: String,
}

impl AddGuard {
    pub(super) fn new(running: &Running, name: &str) -> AddGuard {
        if let Ok(mut set) = running.lock() {
            set.adding.insert(name.to_owned());
        }
        AddGuard {
            running: Arc::clone(running),
            name: name.to_owned(),
        }
    }
}

impl Drop for AddGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = self.running.lock() {
            set.adding.remove(&self.name);
        }
    }
}
