//! What the member's file store does after an error (RFC 0022, "On a
//! member"; pm, 2026-12-18, NOC-953): an add or a download that met an
//! error, of its bytes or of the storage, is over, and every later push and
//! its finish fail; a file whose rename fails loses the row written for it,
//! so `stored_files` holds a row only for a file the store holds whole; and
//! a download finished early keeps its `.part` for a new one to resume.

#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use std::io;

use ncdb_core::file_reference::FileReference;
use ncdb_core::file_store::{FileStore, MemoryStorage, Storage, StoreError, layout};
use ncdb_core::ids::SpaceId;
use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file::{self, Sealed};
use ncdb_core::view::View;

use view_support::*;

const SPACE: SpaceId = SpaceId([0x51; 16]);
const CHUNK: usize = sealed_file::CHUNK;

fn sealed(size: usize) -> (Sealed, FileReference) {
    let file: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    let key = FileKey::generate();
    let sealed = sealed_file::seal(&key, &file).expect("below 1 GiB");
    let reference = FileReference {
        id: sealed.id,
        key,
        size: size as u64,
        media_type: "image/jpeg".into(),
        name: None,
    };
    (sealed, reference)
}

/// Memory storage that fails as told: every rename, or every append after
/// the first `appends`. A failing rename first counts the rows of
/// `stored_files` through `db`, to show what the store wrote before it.
struct Faulty {
    inner: MemoryStorage,
    fail_rename: bool,
    appends: Option<usize>,
    db: Option<rusqlite::Connection>,
    rows_at_rename: Option<i64>,
    /// A length to report for every `.part` and `.adding`, as a storage
    /// whose bytes did not all arrive does.
    lie: Option<u64>,
}

impl Faulty {
    fn new() -> Faulty {
        Faulty {
            inner: MemoryStorage::default(),
            fail_rename: false,
            appends: None,
            db: None,
            rows_at_rename: None,
            lie: None,
        }
    }
}

impl Storage for Faulty {
    fn size(&self, name: &str) -> io::Result<Option<u64>> {
        match self.lie {
            Some(len) if name.ends_with(".part") || layout::is_adding(name) => Ok(Some(len)),
            _ => self.inner.size(name),
        }
    }
    fn read(&self, name: &str, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(name, offset, buf)
    }
    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        match &mut self.appends {
            Some(0) => return Err(io::Error::other("the disk is full")),
            Some(left) => *left -= 1,
            None => {}
        }
        self.inner.append(name, bytes)
    }
    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        self.inner.truncate(name, len)
    }
    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        if !self.fail_rename {
            return self.inner.rename(from, to);
        }
        if let Some(db) = &self.db {
            self.rows_at_rename = Some(
                db.query_row("SELECT count(*) FROM stored_files", [], |row| row.get(0))
                    .unwrap(),
            );
        }
        Err(io::Error::other("the rename failed"))
    }
    fn remove(&mut self, name: &str) -> io::Result<()> {
        self.inner.remove(name)
    }
    fn list(&self) -> io::Result<Vec<String>> {
        self.inner.list()
    }
}

fn names(store: &FileStore<Faulty>) -> Vec<String> {
    store.storage().inner.names()
}

#[test]
fn a_download_whose_rename_fails_drops_the_row_it_wrote_and_is_over() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut storage = Faulty::new();
    storage.fail_rename = true;
    storage.db = Some(db.connect());
    let mut store = FileStore::new(storage, &mut view).unwrap();
    let (sealed, reference) = sealed(CHUNK + 1);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    assert!(matches!(
        download.finish(&mut store, &mut view),
        Err(StoreError::Io(_))
    ));

    assert_eq!(
        store.storage().rows_at_rename,
        Some(1),
        "the row comes first"
    );
    assert_eq!(view.stored_file(SPACE, reference.id).unwrap(), None);
    assert!(!names(&store).contains(&layout::file(SPACE, reference.id)));
    assert!(names(&store).contains(&layout::part(SPACE, reference.id)));
}

#[test]
fn an_add_whose_rename_fails_drops_the_row_it_wrote() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut storage = Faulty::new();
    storage.fail_rename = true;
    storage.db = Some(db.connect());
    let mut store = FileStore::new(storage, &mut view).unwrap();
    let mut adding = store.add(SPACE, 100).unwrap();
    adding.push(&mut store, &[3; 100]).unwrap();
    assert!(matches!(
        adding.finish(&mut store, &mut view),
        Err(StoreError::Io(_))
    ));

    assert_eq!(
        store.storage().rows_at_rename,
        Some(1),
        "the row comes first"
    );
    assert_eq!(view.uncommitted_stored_files().unwrap(), vec![]);
    assert_eq!(view.stored_files_size().unwrap(), 0);
    assert!(names(&store).iter().all(|name| layout::is_adding(name)));
}

#[test]
fn after_an_error_an_add_refuses_every_push_and_its_finish() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(Faulty::new(), &mut view).unwrap();
    let mut adding = store.add(SPACE, 10).unwrap();
    assert!(matches!(
        adding.push(&mut store, &[1; 11]),
        Err(StoreError::Length)
    ));
    assert!(matches!(
        adding.push(&mut store, &[1; 10]),
        Err(StoreError::Over)
    ));
    assert!(matches!(
        adding.finish(&mut store, &mut view),
        Err(StoreError::Over)
    ));
    assert!(names(&store).is_empty());
    assert_eq!(view.uncommitted_stored_files().unwrap(), vec![]);
}

#[test]
fn after_a_storage_error_an_add_refuses_every_push_and_its_finish() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut storage = Faulty::new();
    storage.appends = Some(0);
    let mut store = FileStore::new(storage, &mut view).unwrap();
    let mut adding = store.add(SPACE, 10).unwrap();
    assert!(matches!(
        adding.push(&mut store, &[1; 5]),
        Err(StoreError::Io(_))
    ));
    store.storage_mut().appends = None;
    assert!(matches!(
        adding.push(&mut store, &[1; 5]),
        Err(StoreError::Over)
    ));
    assert!(matches!(
        adding.finish(&mut store, &mut view),
        Err(StoreError::Over)
    ));
    assert!(names(&store).iter().all(|name| layout::is_adding(name)));
    assert_eq!(view.uncommitted_stored_files().unwrap(), vec![]);
}

#[test]
fn after_a_storage_error_a_download_refuses_the_rest_of_its_bytes() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut storage = Faulty::new();
    storage.appends = Some(0);
    let mut store = FileStore::new(storage, &mut view).unwrap();
    let (sealed, reference) = sealed(3 * CHUNK);
    let first = sealed_file::HEADER_LEN + CHUNK + sealed_file::CHUNK_OVERHEAD;
    let mut download = store.download(SPACE, &reference).unwrap();
    assert!(matches!(
        download.push(&mut store, &sealed.bytes[..first]),
        Err(StoreError::Io(_))
    ));
    store.storage_mut().appends = None;
    // The chunks the failed append lost must not be skipped.
    assert!(matches!(
        download.push(&mut store, &sealed.bytes[first..]),
        Err(StoreError::Over)
    ));
    assert!(matches!(
        download.finish(&mut store, &mut view),
        Err(StoreError::Over)
    ));
    assert!(!names(&store).contains(&layout::file(SPACE, reference.id)));
    assert_eq!(view.stored_file(SPACE, reference.id).unwrap(), None);
}

#[test]
fn after_a_storage_error_a_download_refuses_its_finish() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut storage = Faulty::new();
    storage.appends = Some(0);
    let mut store = FileStore::new(storage, &mut view).unwrap();
    let (sealed, reference) = sealed(CHUNK + 1);
    let mut download = store.download(SPACE, &reference).unwrap();
    assert!(matches!(
        download.push(&mut store, &sealed.bytes),
        Err(StoreError::Io(_))
    ));
    store.storage_mut().appends = None;
    assert!(matches!(
        download.finish(&mut store, &mut view),
        Err(StoreError::Over)
    ));
    assert!(!names(&store).contains(&layout::file(SPACE, reference.id)));
    assert_eq!(view.stored_file(SPACE, reference.id).unwrap(), None);
}

#[test]
fn a_download_finished_early_is_incomplete_keeps_its_part_and_a_new_one_resumes_from_it() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(Faulty::new(), &mut view).unwrap();
    let (sealed, reference) = sealed(3 * CHUNK);
    let held = sealed_file::HEADER_LEN + CHUNK + sealed_file::CHUNK_OVERHEAD;
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes[..held]).unwrap();
    assert!(matches!(
        download.finish(&mut store, &mut view),
        Err(StoreError::Incomplete)
    ));
    assert_eq!(
        store
            .storage()
            .inner
            .get(&layout::part(SPACE, reference.id))
            .map(Vec::len),
        Some(held)
    );

    let mut again = store.download(SPACE, &reference).unwrap();
    assert_eq!(again.resume_from(), held as u64);
    again.push(&mut store, &sealed.bytes[held..]).unwrap();
    again.finish(&mut store, &mut view).unwrap();
    assert!(names(&store).contains(&layout::file(SPACE, reference.id)));
}

/// Downloads `sealed` whole into `store`.
fn download_whole(
    store: &mut FileStore<Faulty>,
    view: &mut View,
    sealed: &Sealed,
    reference: &FileReference,
) {
    let mut download = store.download(SPACE, reference).unwrap();
    download.push(store, &sealed.bytes).unwrap();
    download.finish(store, view).unwrap();
}

#[test]
fn a_download_of_a_file_held_whole_is_refused_and_touches_nothing() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(Faulty::new(), &mut view).unwrap();
    let (sealed, reference) = sealed(CHUNK + 1);
    download_whole(&mut store, &mut view, &sealed, &reference);
    view.note_stored_file_opened(SPACE, reference.id, 42)
        .unwrap();
    let record = view.stored_file(SPACE, reference.id).unwrap();

    assert!(matches!(
        store.download(SPACE, &reference),
        Err(StoreError::Here)
    ));
    assert_eq!(names(&store), vec![layout::file(SPACE, reference.id)]);
    assert_eq!(view.stored_file(SPACE, reference.id).unwrap(), record);
}

#[test]
fn a_failed_rename_keeps_a_row_this_download_did_not_write() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut storage = Faulty::new();
    storage.fail_rename = true;
    let mut store = FileStore::new(storage, &mut view).unwrap();
    let (sealed, reference) = sealed(CHUNK + 1);
    // A row written by someone else, which the next open reconciles.
    view.note_stored_file(SPACE, reference.id, sealed.bytes.len() as u64)
        .unwrap();
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    assert!(matches!(
        download.finish(&mut store, &mut view),
        Err(StoreError::Io(_))
    ));
    assert!(view.stored_file(SPACE, reference.id).unwrap().is_some());
}

#[test]
fn a_downloaded_file_s_row_is_written_committed_in_one_step() {
    let db = MemDb::new();
    let keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    // A database that refuses every update of the table: a row that needs
    // an update after its insert is never committed.
    keep.execute_batch(
        "CREATE TRIGGER no_update BEFORE UPDATE ON stored_files
         BEGIN SELECT RAISE(ABORT, 'no update'); END;",
    )
    .unwrap();
    let mut store = FileStore::new(Faulty::new(), &mut view).unwrap();
    let (sealed, reference) = sealed(CHUNK + 1);
    download_whole(&mut store, &mut view, &sealed, &reference);
    let record = view.stored_file(SPACE, reference.id).unwrap().unwrap();
    assert!(record.committed);
    assert!(names(&store).contains(&layout::file(SPACE, reference.id)));
}

#[test]
fn a_second_download_of_a_file_is_refused_while_the_first_runs() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(Faulty::new(), &mut view).unwrap();
    let (sealed, reference) = sealed(3 * CHUNK);
    let mut first = store.download(SPACE, &reference).unwrap();
    first.push(&mut store, &sealed.bytes[..1000]).unwrap();
    assert!(matches!(
        store.download(SPACE, &reference),
        Err(StoreError::Running)
    ));

    // Once the first is gone, a new one resumes from its `.part`.
    drop(first);
    let mut again = store.download(SPACE, &reference).unwrap();
    let from = again.resume_from() as usize;
    again.push(&mut store, &sealed.bytes[from..]).unwrap();
    again.finish(&mut store, &mut view).unwrap();
    assert_eq!(
        store
            .storage()
            .inner
            .get(&layout::file(SPACE, reference.id)),
        Some(&sealed.bytes)
    );
}

#[test]
fn two_adds_never_share_a_name() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(Faulty::new(), &mut view).unwrap();
    let mut one = store.add(SPACE, 100).unwrap();
    let mut two = store.add(SPACE, 100).unwrap();
    one.push(&mut store, &[1; 100]).unwrap();
    two.push(&mut store, &[1; 100]).unwrap();
    assert_eq!(names(&store).len(), 2);
    let (a, _) = one.finish(&mut store, &mut view).unwrap();
    let (b, _) = two.finish(&mut store, &mut view).unwrap();
    assert_ne!(a, b);
}

#[test]
fn a_download_that_is_over_never_frees_the_place_of_the_next_one() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(Faulty::new(), &mut view).unwrap();
    let (sealed, reference) = sealed(3 * CHUNK);
    let mut bytes = sealed.bytes.clone();
    bytes[sealed_file::HEADER_LEN + 9] ^= 1;
    let mut first = store.download(SPACE, &reference).unwrap();
    assert!(first.push(&mut store, &bytes).is_err());
    let second = store.download(SPACE, &reference).unwrap();
    drop(first);
    assert!(matches!(
        store.download(SPACE, &reference),
        Err(StoreError::Running)
    ));
    drop(second);
    assert!(store.download(SPACE, &reference).is_ok());
}

#[test]
fn a_download_whose_part_has_another_length_does_not_take_the_name() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(Faulty::new(), &mut view).unwrap();
    let (sealed, reference) = sealed(CHUNK + 1);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    store.storage_mut().lie = Some(sealed.bytes.len() as u64 - 1);
    assert!(matches!(
        download.finish(&mut store, &mut view),
        Err(StoreError::Damaged(sealed_file::Damaged::Size))
    ));
    store.storage_mut().lie = None;
    assert!(!names(&store).contains(&layout::file(SPACE, reference.id)));
    assert_eq!(view.stored_file(SPACE, reference.id).unwrap(), None);
}

#[test]
fn an_add_whose_file_has_another_length_does_not_take_the_name() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(Faulty::new(), &mut view).unwrap();
    let mut adding = store.add(SPACE, 100).unwrap();
    adding.push(&mut store, &[5; 100]).unwrap();
    store.storage_mut().lie = Some(3);
    assert!(matches!(
        adding.finish(&mut store, &mut view),
        Err(StoreError::Damaged(sealed_file::Damaged::Size))
    ));
    store.storage_mut().lie = None;
    assert!(names(&store).iter().all(|name| layout::is_adding(name)));
    assert_eq!(view.uncommitted_stored_files().unwrap(), vec![]);
}
