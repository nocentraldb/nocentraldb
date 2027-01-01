//! How the member's file store tidies up (RFC 0022, "On a member"; pm,
//! 2026-12-29, NOC-853): it removes a leftover `.adding`, removes a file
//! under its own name that has no row, since a row is written before the
//! name and such a file was being let go, and forgets a row whose file is
//! not there whole. A store can be built without tidying, as a browser
//! does, and tidy later from a listing taken at any time; it never touches
//! a file this store is adding or downloading meanwhile.

#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::file_reference::FileReference;
use ncdb_core::file_store::{FileStore, Local, MemoryStorage, Storage, layout};
use ncdb_core::ids::SpaceId;
use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file::{self, FileId, Sealed};
use ncdb_core::view::View;

use view_support::*;

const SPACE: SpaceId = SpaceId([0x52; 16]);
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

/// Storage with what a killed app leaves: a leftover `.adding`, a file
/// under its own name without a row (killed during a release), and a row
/// without its file (killed between the row and the rename).
fn left_behind(view: &mut View) -> (MemoryStorage, FileId, FileId, String) {
    let mut storage = MemoryStorage::default();
    let adding = layout::adding(SPACE, [0x11; 16]);
    storage.append(&adding, &[1, 2, 3]).unwrap();
    let (unrowed, unrowed_ref) = sealed(10);
    storage
        .append(&layout::file(SPACE, unrowed_ref.id), &unrowed.bytes)
        .unwrap();
    let (gone, gone_ref) = sealed(20);
    view.note_stored_file(SPACE, gone_ref.id, gone.bytes.len() as u64)
        .unwrap();
    (storage, unrowed_ref.id, gone_ref.id, adding)
}

#[test]
fn a_store_built_without_tidying_touches_nothing() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let (storage, unrowed, gone, adding) = left_behind(&mut view);
    let store = FileStore::untidied(storage);
    assert!(store.storage().get(&adding).is_some());
    assert!(store.storage().get(&layout::file(SPACE, unrowed)).is_some());
    assert!(view.stored_file(SPACE, gone).unwrap().is_some());
}

#[test]
fn tidying_removes_a_leftover_add_and_a_file_without_a_row_and_forgets_a_row_without_a_file() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let (storage, unrowed, gone, adding) = left_behind(&mut view);
    let mut store = FileStore::untidied(storage);
    let listed = store.storage().list().unwrap();
    store.tidy(&mut view, &listed).unwrap();
    assert!(store.storage().get(&adding).is_none());
    assert!(store.storage().get(&layout::file(SPACE, unrowed)).is_none());
    assert_eq!(view.stored_file(SPACE, gone).unwrap(), None);
}

#[test]
fn opening_a_store_removes_a_file_without_a_row_on_every_target() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let (storage, unrowed, _, _) = left_behind(&mut view);
    let store = FileStore::new(storage, &mut view).unwrap();
    assert!(store.storage().get(&layout::file(SPACE, unrowed)).is_none());
}

#[test]
fn tidying_keeps_an_add_that_runs_meanwhile_and_the_add_finishes() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::untidied(MemoryStorage::default());
    let bytes: Vec<u8> = (0..3 * CHUNK).map(|i| (i % 7) as u8).collect();
    let mut add = store.add(SPACE, bytes.len() as u64).unwrap();
    add.push(&mut store, &bytes[..CHUNK + 5]).unwrap();
    // The listing the tidying works from holds the running add's file.
    let listed = store.storage().list().unwrap();
    assert!(listed.iter().any(|name| layout::is_adding(name)));
    store.tidy(&mut view, &listed).unwrap();
    assert!(
        store
            .storage()
            .list()
            .unwrap()
            .iter()
            .any(|name| layout::is_adding(name))
    );
    add.push(&mut store, &bytes[CHUNK + 5..]).unwrap();
    let (id, _) = add.finish(&mut store, &mut view).unwrap();
    assert_eq!(store.local(SPACE, id).unwrap(), Local::Here);
    assert!(view.stored_file(SPACE, id).unwrap().is_some());
}

#[test]
fn tidying_keeps_a_download_that_runs_meanwhile_and_the_download_finishes() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::untidied(MemoryStorage::default());
    let (sealed, reference) = sealed(2 * CHUNK);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes[..CHUNK]).unwrap();
    let listed = store.storage().list().unwrap();
    store.tidy(&mut view, &listed).unwrap();
    assert!(
        store
            .storage()
            .get(&layout::part(SPACE, reference.id))
            .is_some()
    );
    download.push(&mut store, &sealed.bytes[CHUNK..]).unwrap();
    download.finish(&mut store, &mut view).unwrap();
    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Here);
}

#[test]
fn tidying_from_an_older_listing_keeps_what_was_written_since() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::untidied(MemoryStorage::default());
    // The listing is taken before a download finishes a file.
    let listed = store.storage().list().unwrap();
    let (sealed, reference) = sealed(10);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    download.finish(&mut store, &mut view).unwrap();
    store.tidy(&mut view, &listed).unwrap();
    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Here);
    assert!(view.stored_file(SPACE, reference.id).unwrap().is_some());
}

/// A storage whose renames wait until the test applies them, as a
/// browser's do until its call settles: meanwhile the file is under
/// neither name.
#[derive(Default)]
struct Deferred {
    inner: MemoryStorage,
    renames: Vec<(String, Vec<u8>)>,
    /// How many removes succeed before every later one fails.
    removes_left: Option<usize>,
}

impl Deferred {
    fn apply(&mut self) {
        for (to, bytes) in std::mem::take(&mut self.renames) {
            self.inner.append(&to, &bytes).unwrap();
        }
    }
}

impl Storage for Deferred {
    fn size(&self, name: &str) -> std::io::Result<Option<u64>> {
        self.inner.size(name)
    }
    fn read(&self, name: &str, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(name, offset, buf)
    }
    fn append(&mut self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.inner.append(name, bytes)
    }
    fn truncate(&mut self, name: &str, len: u64) -> std::io::Result<()> {
        self.inner.truncate(name, len)
    }
    fn rename(&mut self, from: &str, to: &str) -> std::io::Result<()> {
        let bytes = self
            .inner
            .get(from)
            .cloned()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
        self.inner.remove(from)?;
        self.renames.push((to.to_owned(), bytes));
        Ok(())
    }
    fn remove(&mut self, name: &str) -> std::io::Result<()> {
        if let Some(left) = &mut self.removes_left {
            if *left == 0 {
                return Err(std::io::Error::other("the page gave the database up"));
            }
            *left -= 1;
        }
        self.inner.remove(name)
    }
    fn list(&self) -> std::io::Result<Vec<String>> {
        self.inner.list()
    }
}

#[test]
fn an_add_between_its_row_and_its_name_is_kept_by_a_tidying_while_held() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::untidied(Deferred::default());
    let bytes = vec![3u8; 2 * CHUNK + 9];
    let mut add = store.add(SPACE, bytes.len() as u64).unwrap();
    add.push(&mut store, &bytes).unwrap();
    let (id, _) = add.finish(&mut store, &mut view).unwrap();
    // The row is written, the rename not done yet: the add's caller holds
    // the file until it is.
    let held = store.hold(SPACE, id);
    let listed = store.storage().list().unwrap();
    store.tidy(&mut view, &listed).unwrap();
    assert!(
        view.stored_file(SPACE, id).unwrap().is_some(),
        "the row stays"
    );
    store.storage_mut().apply();
    drop(held);
    let listed = store.storage().list().unwrap();
    store.tidy(&mut view, &listed).unwrap();
    assert!(view.stored_file(SPACE, id).unwrap().is_some());
    assert_eq!(store.local(SPACE, id).unwrap(), Local::Here);
}

#[test]
fn a_download_between_its_row_and_its_name_is_kept_by_a_tidying_while_held() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::untidied(Deferred::default());
    let (sealed, reference) = sealed(CHUNK + 3);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    download.finish(&mut store, &mut view).unwrap();
    let held = store.hold(SPACE, reference.id);
    let listed = store.storage().list().unwrap();
    store.tidy(&mut view, &listed).unwrap();
    store.storage_mut().apply();
    drop(held);
    let listed = store.storage().list().unwrap();
    store.tidy(&mut view, &listed).unwrap();
    assert!(view.stored_file(SPACE, reference.id).unwrap().is_some());
    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Here);
}

#[test]
fn a_tidying_that_stops_after_its_first_removal_removes_nothing_a_change_names() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::untidied(Deferred::default());
    // A file a download made whole, with its row.
    let (sealed_file, reference) = sealed(30);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed_file.bytes).unwrap();
    download.finish(&mut store, &mut view).unwrap();
    store.storage_mut().apply();
    // Two leftovers of killed adds; every remove after the first fails.
    for nonce in [[0x21; 16], [0x22; 16]] {
        store
            .storage_mut()
            .append(&layout::adding(SPACE, nonce), &[1])
            .unwrap();
    }
    store.storage_mut().removes_left = Some(1);
    let listed = store.storage().list().unwrap();
    store.tidy(&mut view, &listed).unwrap();
    assert!(view.stored_file(SPACE, reference.id).unwrap().is_some());
    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Here);
    let left = store
        .storage()
        .list()
        .unwrap()
        .into_iter()
        .filter(|name| layout::is_adding(name))
        .count();
    assert_eq!(
        left, 1,
        "the leftover it could not remove stays for the next tidying"
    );
}
