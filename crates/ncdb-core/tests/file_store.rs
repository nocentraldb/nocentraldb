//! The member's store of stored files (RFC 0022, "On a member" and "At the
//! relay"; pm, 2026-12-17, NOC-953): a download lands under the file's own
//! name only once every chunk and the file id verified, resumes from what
//! its `.part` holds, and leaves nothing when it is damaged; a file is
//! opened chunk by chunk, checked as it is read; an upload reads its parts
//! from the store; and `stored_files` records what the store holds.

#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::file_reference::FileReference;
use ncdb_core::file_store::{FileStore, Local, MemoryStorage, Storage, StoreError, layout};
use ncdb_core::ids::SpaceId;
use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file::{self, Damaged, Sealed};
use ncdb_core::view::View;

use view_support::*;

const SPACE: SpaceId = SpaceId([0x51; 16]);
const CHUNK: usize = sealed_file::CHUNK;
const NOON: u64 = 1_794_312_000_000;

fn file(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

/// A file of `size` bytes sealed under a fresh key, and its reference.
fn sealed(size: usize) -> (Vec<u8>, Sealed, FileReference) {
    let file = file(size);
    let key = FileKey::generate();
    let sealed = sealed_file::seal(&key, &file).expect("below 1 GiB");
    let reference = FileReference {
        id: sealed.id,
        key,
        size: size as u64,
        media_type: "image/jpeg".into(),
        name: None,
    };
    (file, sealed, reference)
}

fn view(db: &MemDb) -> View {
    View::open(&db.0, &lock()).unwrap()
}

/// Opens the stored file whole into a vector.
fn read(
    store: &FileStore<MemoryStorage>,
    view: &mut View,
    reference: &FileReference,
) -> Result<Vec<u8>, StoreError> {
    let mut bytes = Vec::new();
    store.open(view, SPACE, reference, NOON, |piece| {
        bytes.extend_from_slice(piece)
    })?;
    Ok(bytes)
}

#[test]
fn a_download_lands_under_its_name_only_once_it_verified_and_is_recorded() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (file, sealed, reference) = sealed(2 * CHUNK + 9);
    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Absent);

    let mut download = store.download(SPACE, &reference).unwrap();
    assert_eq!(download.resume_from(), 0);
    let half = sealed.bytes.len() / 2;
    download.push(&mut store, &sealed.bytes[..half]).unwrap();
    assert!(
        matches!(store.local(SPACE, reference.id).unwrap(), Local::Partial(n) if n > 0 && n <= half as u64)
    );
    assert!(
        store
            .storage()
            .get(&layout::file(SPACE, reference.id))
            .is_none()
    );
    download.push(&mut store, &sealed.bytes[half..]).unwrap();
    download.finish(&mut store, &mut view).unwrap();

    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Here);
    assert!(
        store
            .storage()
            .get(&layout::part(SPACE, reference.id))
            .is_none()
    );
    assert_eq!(
        store.storage().get(&layout::file(SPACE, reference.id)),
        Some(&sealed.bytes)
    );
    let record = view.stored_file(SPACE, reference.id).unwrap().unwrap();
    assert_eq!(record.sealed_size, sealed.bytes.len() as u64);
    assert!(
        record.committed,
        "a file loaded from the relay is committed there"
    );
    assert_eq!(read(&store, &mut view, &reference).unwrap(), file);
}

#[test]
fn a_broken_download_resumes_from_what_its_part_holds() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (file, sealed, reference) = sealed(3 * CHUNK);
    let cut = sealed_file::HEADER_LEN + CHUNK + 40 + 500;
    let mut first = store.download(SPACE, &reference).unwrap();
    first.push(&mut store, &sealed.bytes[..cut]).unwrap();
    drop(first);

    // The app restarts: a new download picks up what the store kept.
    let mut store = FileStore::new(store.into_storage(), &mut view).unwrap();
    let mut resumed = store.download(SPACE, &reference).unwrap();
    let from = resumed.resume_from() as usize;
    assert_eq!(from, sealed_file::HEADER_LEN + CHUNK + 40);
    resumed.push(&mut store, &sealed.bytes[from..]).unwrap();
    resumed.finish(&mut store, &mut view).unwrap();
    assert_eq!(read(&store, &mut view, &reference).unwrap(), file);
}

#[test]
fn a_download_damaged_in_its_size_leaves_nothing_behind() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (_, sealed, reference) = sealed(2 * CHUNK);
    let bytes = [sealed.bytes.as_slice(), &[0]].concat();
    let mut download = store.download(SPACE, &reference).unwrap();
    let error = download.push(&mut store, &bytes).err();
    assert!(
        matches!(error, Some(StoreError::Damaged(Damaged::Size))),
        "{error:?}"
    );
    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Absent);
    assert!(store.storage().is_empty());
    assert_eq!(view.stored_file(SPACE, reference.id).unwrap(), None);
}

#[test]
fn chunks_that_verify_under_another_id_leave_nothing_behind() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (_, sealed, mut reference) = sealed(CHUNK + 1);
    reference.id = sealed_file::FileId([7; 32]);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    let error = download.finish(&mut store, &mut view).err();
    assert!(
        matches!(error, Some(StoreError::Damaged(Damaged::Id))),
        "{error:?}"
    );
    assert!(store.storage().is_empty());
    assert_eq!(view.stored_file(SPACE, reference.id).unwrap(), None);
}

#[test]
fn opening_a_file_notes_the_last_opening_and_a_changed_byte_is_damage() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (_, sealed, reference) = sealed(CHUNK + 1);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    download.finish(&mut store, &mut view).unwrap();
    read(&store, &mut view, &reference).unwrap();
    assert_eq!(
        view.stored_file(SPACE, reference.id)
            .unwrap()
            .unwrap()
            .last_opened,
        Some(NOON)
    );

    let name = layout::file(SPACE, reference.id);
    store.storage_mut().get_mut(&name).unwrap()[100] ^= 1;
    let error = read(&store, &mut view, &reference).err();
    assert!(
        matches!(error, Some(StoreError::Damaged(Damaged::Chunk(0)))),
        "{error:?}"
    );
}

#[test]
fn opening_a_file_the_store_does_not_hold_is_not_local() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (_, _, reference) = sealed(10);
    assert!(matches!(
        read(&store, &mut view, &reference),
        Err(StoreError::NotLocal)
    ));
}

#[test]
fn an_upload_reads_its_parts_from_the_store_and_they_hash_to_the_id() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    // Above one part of 8 MiB.
    let (_, sealed, reference) = sealed(sealed_file::PART + 1000);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    download.finish(&mut store, &mut view).unwrap();

    let parts = store.part_hashes(SPACE, reference.id).unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(sealed_file::file_id(&parts), reference.id);
    let first = store.read_part(SPACE, reference.id, 0).unwrap();
    let second = store.read_part(SPACE, reference.id, 1).unwrap();
    assert_eq!(first.len(), sealed_file::PART);
    assert_eq!([first, second].concat(), sealed.bytes);
}

/// Adds `file` to `store` in pieces of `piece` bytes.
fn add<S: Storage>(
    store: &mut FileStore<S>,
    view: &mut View,
    file: &[u8],
    piece: usize,
) -> Result<(sealed_file::FileId, FileKey), StoreError> {
    let mut adding = store.add(SPACE, file.len() as u64)?;
    for piece in file.chunks(piece) {
        adding.push(store, piece)?;
    }
    adding.finish(store, view)
}

#[test]
fn an_added_file_is_sealed_as_it_is_read_and_recorded_uncommitted() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let file = file(3 * CHUNK + 5);
    let mut adding = store.add(SPACE, file.len() as u64).unwrap();
    adding.push(&mut store, &file[..CHUNK + 3]).unwrap();
    assert!(
        store
            .storage()
            .names()
            .iter()
            .all(|name| layout::is_adding(name))
    );
    adding.push(&mut store, &file[CHUNK + 3..]).unwrap();
    let (id, key) = adding.finish(&mut store, &mut view).unwrap();

    assert_eq!(store.local(SPACE, id).unwrap(), Local::Here);
    assert_eq!(store.storage().names(), vec![layout::file(SPACE, id)]);
    let sealed = store.storage().get(&layout::file(SPACE, id)).unwrap();
    let opened = sealed_file::open(&key, id, file.len() as u64, sealed).unwrap();
    assert_eq!(*opened, file);
    let record = view.stored_file(SPACE, id).unwrap().unwrap();
    assert_eq!(record.sealed_size, sealed.len() as u64);
    assert!(!record.committed, "the relay has not seen it yet");
    assert_eq!(view.uncommitted_stored_files().unwrap(), vec![(SPACE, id)]);
}

#[test]
fn an_empty_file_can_be_added() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (id, key) = add(&mut store, &mut view, &[], 1).unwrap();
    let sealed = store.storage().get(&layout::file(SPACE, id)).unwrap();
    assert!(sealed_file::open(&key, id, 0, sealed).unwrap().is_empty());
}

#[test]
fn an_add_given_more_or_fewer_bytes_than_its_size_leaves_nothing() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let mut adding = store.add(SPACE, 10).unwrap();
    let error = adding.push(&mut store, &file(11)).err();
    assert!(matches!(error, Some(StoreError::Length)), "{error:?}");
    assert!(store.storage().is_empty());

    let mut adding = store.add(SPACE, 10).unwrap();
    adding.push(&mut store, &file(9)).unwrap();
    let error = adding.finish(&mut store, &mut view).err();
    assert!(matches!(error, Some(StoreError::Length)), "{error:?}");
    assert!(store.storage().is_empty());
    assert_eq!(view.uncommitted_stored_files().unwrap(), vec![]);
}

#[test]
fn a_file_above_one_gib_is_refused_before_anything_is_stored() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let error = store.add(SPACE, sealed_file::LARGEST + 1).err();
    assert!(matches!(error, Some(StoreError::TooLarge)), "{error:?}");
    assert!(store.storage().is_empty());
}

#[test]
fn opening_the_store_again_removes_a_leftover_add_and_keeps_a_download() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let mut adding = store.add(SPACE, 3 * CHUNK as u64).unwrap();
    adding.push(&mut store, &file(CHUNK)).unwrap();
    drop(adding);
    let (_, sealed, reference) = sealed(2 * CHUNK);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes[..CHUNK]).unwrap();
    drop(download);
    assert_eq!(store.storage().names().len(), 2);

    let store = FileStore::new(store.into_storage(), &mut view).unwrap();
    assert_eq!(
        store.storage().names(),
        vec![layout::part(SPACE, reference.id)]
    );
}

#[test]
fn a_file_added_is_recorded_unset_and_one_downloaded_is_not() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let content = file(CHUNK + 3);
    let mut add = store.add(SPACE, content.len() as u64).unwrap();
    add.push(&mut store, &content).unwrap();
    let (id, _) = add.finish(&mut store, &mut view).unwrap();
    assert!(view.stored_file_unset(SPACE, id).unwrap());
    assert!(!view.stored_file(SPACE, id).unwrap().unwrap().committed);

    let (_, sealed, reference) = sealed(CHUNK + 5);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    download.finish(&mut store, &mut view).unwrap();
    assert!(!view.stored_file_unset(SPACE, reference.id).unwrap());
}

#[test]
fn remove_deletes_the_file_and_then_its_row() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let content = file(100);
    let mut add = store.add(SPACE, 100).unwrap();
    add.push(&mut store, &content).unwrap();
    let (id, _) = add.finish(&mut store, &mut view).unwrap();
    assert_eq!(store.local(SPACE, id).unwrap(), Local::Here);

    store.remove(&mut view, SPACE, id).unwrap();
    assert_eq!(store.local(SPACE, id).unwrap(), Local::Absent);
    assert_eq!(view.stored_file(SPACE, id).unwrap(), None);
    // Removing it again is no error.
    store.remove(&mut view, SPACE, id).unwrap();
}

#[test]
fn a_store_that_joins_another_cleans_nothing_and_shares_its_downloads() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let first = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let mut storage = MemoryStorage::default();
    let adding = layout::adding(SPACE, [7; 16]);
    ncdb_core::file_store::Storage::append(&mut storage, &adding, b"sealed so far").unwrap();
    let mut second = FileStore::join(storage, first.downloads());
    assert!(
        second.storage().get(&adding).is_some(),
        "another handle's add stays"
    );

    let (_, _, reference) = sealed(CHUNK);
    let mut first = first;
    let running = first.download(SPACE, &reference).unwrap();
    assert!(matches!(
        second.download(SPACE, &reference),
        Err(StoreError::Running)
    ));
    drop(running);
    assert!(second.download(SPACE, &reference).is_ok());
}

#[test]
fn a_part_another_process_wrote_to_as_well_is_never_named_the_file() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (_, sealed, reference) = sealed(2 * CHUNK + 9);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    // Another process appended to the same `.part` meanwhile.
    use ncdb_core::file_store::Storage as _;
    store
        .storage_mut()
        .append(&layout::part(SPACE, reference.id), b"more")
        .unwrap();

    let refused = download.finish(&mut store, &mut view).unwrap_err();
    assert!(
        matches!(refused, StoreError::Damaged(Damaged::Size)),
        "{refused:?}"
    );
    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Absent);
    assert_eq!(view.stored_file(SPACE, reference.id).unwrap(), None);
}

#[test]
fn a_copy_into_another_space_is_whole_there_committed_and_leaves_the_first() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let to = SpaceId([0x52; 16]);
    let file = file(2 * CHUNK + 7);
    let (id, _) = add(&mut store, &mut view, &file, CHUNK).unwrap();

    store.copy(&mut view, SPACE, to, id).unwrap();
    assert_eq!(store.local(to, id).unwrap(), Local::Here);
    assert_eq!(store.local(SPACE, id).unwrap(), Local::Here);
    let record = view.stored_file(to, id).unwrap().unwrap();
    assert!(record.committed, "the relay holds the copy");
    assert_eq!(
        store.storage().get(&layout::file(to, id)),
        store.storage().get(&layout::file(SPACE, id))
    );
    assert!(
        store
            .storage()
            .names()
            .iter()
            .all(|name| !layout::is_adding(name))
    );
    // A second copy changes nothing.
    store.copy(&mut view, SPACE, to, id).unwrap();
}

#[test]
fn a_copy_of_a_file_the_store_does_not_hold_is_not_local() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (_, sealed, _) = sealed(1_000);
    let copied = store.copy(&mut view, SPACE, SpaceId([0x52; 16]), sealed.id);
    assert!(matches!(copied, Err(StoreError::NotLocal)), "{copied:?}");
}

/// A store that reads at most 1000 bytes at a time, short of the buffer
/// and of the end, as a storage may.
#[derive(Default)]
struct Short(MemoryStorage);

impl Storage for Short {
    fn size(&self, name: &str) -> std::io::Result<Option<u64>> {
        self.0.size(name)
    }
    fn read(&self, name: &str, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let len = buf.len().min(1_000);
        self.0.read(name, offset, &mut buf[..len])
    }
    fn append(&mut self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.0.append(name, bytes)
    }
    fn truncate(&mut self, name: &str, len: u64) -> std::io::Result<()> {
        self.0.truncate(name, len)
    }
    fn rename(&mut self, from: &str, to: &str) -> std::io::Result<()> {
        self.0.rename(from, to)
    }
    fn remove(&mut self, name: &str) -> std::io::Result<()> {
        self.0.remove(name)
    }
    fn list(&self) -> std::io::Result<Vec<String>> {
        self.0.list()
    }
}

#[test]
fn a_copy_reads_on_after_a_short_read_until_its_file_ends() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(Short::default(), &mut view).unwrap();
    let to = SpaceId([0x52; 16]);
    let file = file(2 * CHUNK + 7);
    let (id, _) = add(&mut store, &mut view, &file, CHUNK).unwrap();

    store.copy(&mut view, SPACE, to, id).unwrap();
    assert_eq!(
        store.storage().0.get(&layout::file(to, id)),
        store.storage().0.get(&layout::file(SPACE, id))
    );
    assert_eq!(store.local(to, id).unwrap(), Local::Here);
}

/// A store with `room` bytes left for files being added or copied, which
/// fails like a full disk once a write would pass it.
struct Full {
    inner: MemoryStorage,
    room: usize,
}

impl Storage for Full {
    fn size(&self, name: &str) -> std::io::Result<Option<u64>> {
        self.inner.size(name)
    }
    fn read(&self, name: &str, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(name, offset, buf)
    }
    fn append(&mut self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        if layout::is_adding(name) {
            if bytes.len() > self.room {
                return Err(std::io::ErrorKind::QuotaExceeded.into());
            }
            self.room -= bytes.len();
        }
        self.inner.append(name, bytes)
    }
    fn truncate(&mut self, name: &str, len: u64) -> std::io::Result<()> {
        self.inner.truncate(name, len)
    }
    fn rename(&mut self, from: &str, to: &str) -> std::io::Result<()> {
        self.inner.rename(from, to)
    }
    fn remove(&mut self, name: &str) -> std::io::Result<()> {
        self.inner.remove(name)
    }
    fn list(&self) -> std::io::Result<Vec<String>> {
        self.inner.list()
    }
}

#[test]
fn a_copy_that_fills_the_store_midway_leaves_no_name_behind_and_a_second_copy_goes_through() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(
        Full {
            inner: MemoryStorage::default(),
            room: usize::MAX,
        },
        &mut view,
    )
    .unwrap();
    let to = SpaceId([0x52; 16]);
    let file = file((1 << 20) + CHUNK);
    let (id, _) = add(&mut store, &mut view, &file, CHUNK).unwrap();
    // Room for the copy's first piece of 1 MiB only: the second fails.
    store.storage_mut().room = 1 << 20;

    let name = store.copy_name(to);
    let copied = store.copy_as(&mut view, SPACE, id, &name);
    assert!(matches!(copied, Err(StoreError::Io(_))), "{copied:?}");
    assert_eq!(store.local(to, id).unwrap(), Local::Absent);
    assert_eq!(view.stored_file(to, id).unwrap(), None);
    assert_eq!(store.local(SPACE, id).unwrap(), Local::Here);
    assert!(
        store
            .storage()
            .inner
            .names()
            .iter()
            .all(|name| !layout::is_adding(name)),
        "the copy's name is gone"
    );

    store.storage_mut().room = usize::MAX;
    store.copy(&mut view, SPACE, to, id).unwrap();
    assert_eq!(store.local(to, id).unwrap(), Local::Here);
}

#[test]
fn a_copy_name_drawn_before_the_copy_is_kept_from_the_tidying_until_it_is_dropped() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let name = store.copy_name(SpaceId([0x52; 16]));
    // A browser makes the name before the copy writes there.
    store.storage_mut().append(name.name(), &[]).unwrap();
    let listed = store.storage().list().unwrap();

    store.tidy(&mut view, &listed).unwrap();
    assert_eq!(store.storage().size(name.name()).unwrap(), Some(0));
    let made = name.name().to_owned();
    drop(name);
    store.tidy(&mut view, &listed).unwrap();
    assert_eq!(store.storage().size(&made).unwrap(), None);
}
