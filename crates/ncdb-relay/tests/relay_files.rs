//! RFC 0007, "Stored files", on the relay core over SQLite: `file-upload`
//! begins an upload in parts by a writer of the space and grants each part
//! still missing, fixed to its size and SHA-256 hash; a later call by the
//! same member resumes it; `file-commit` checks the parts against the id
//! and the size and records the file; `file-fetch` serves it to a current
//! member; `file-copy` copies it into another space's store. The relay
//! never reads what the bytes say.

mod support;

use std::cell::Cell;

use ncdb_core::membership::Role;
use ncdb_core::sealed_file::{FileId, PART, largest_sealed_size};
use ncdb_relay::conformance::block_on;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::{ErrorCode, FilePut, Granted, PART_URL_VALID_FOR, Pushed, Relay};
use support::files::Sealed;
use support::space::{Space, id};
use support::{TempDir, config, push_one};

thread_local! {
    /// The clock of these tests, which they move.
    static NOW: Cell<u64> = const { Cell::new(1_700_000_000_000) };
}

fn later(ms: u64) {
    NOW.set(NOW.get() + ms);
}

/// A relay with a space of member 0, the admin, in which 1 writes and 2
/// reads, and a second space of 0 alone.
struct Setup {
    relay: Relay<SqliteStore>,
    space: Space,
    other: Space,
    _dir: TempDir,
}

const WRITER: u8 = 1;
const READER: u8 = 2;
const STRANGER: u8 = 3;

fn setup() -> Setup {
    let dir = TempDir::new();
    let mut config = config();
    config.clock = || NOW.get();
    let relay = Relay::new(dir.store(), config);
    let mut space = Space::new(0);
    assert_eq!(push_one(&relay, 0, &space.genesis), Pushed::Accepted(1));
    let genesis = space.genesis.clone();
    let writer = space.add(0, WRITER, Role::Writer, &[&genesis]);
    assert_eq!(push_one(&relay, 0, &writer), Pushed::Accepted(2));
    let reader = space.add(0, READER, Role::Reader, &[&writer]);
    assert_eq!(push_one(&relay, 0, &reader), Pushed::Accepted(3));
    let other = Space::with_nonce(0, [0x77; 16]);
    assert_eq!(push_one(&relay, 0, &other.genesis), Pushed::Accepted(1));
    Setup {
        relay,
        space,
        other,
        _dir: dir,
    }
}

impl Setup {
    fn upload(&self, who: u8, file: &Sealed) -> Result<Granted, ErrorCode> {
        let space = self.space.space;
        block_on(
            self.relay
                .file_upload(id(who), space, file.id, file.size(), file.hashes.clone()),
        )
    }

    /// Puts part `n` of `file` through the token the relay granted for it.
    fn put(&self, granted: &Granted, n: u64, bytes: Vec<u8>) -> FilePut {
        let Granted::Parts(parts) = granted else {
            panic!("no parts granted");
        };
        let part = parts.iter().find(|part| part.n == n).expect("part granted");
        block_on(self.relay.put_part(part.token, bytes)).unwrap()
    }

    fn commit(&self, who: u8, id_: FileId) -> Result<(), ErrorCode> {
        block_on(self.relay.file_commit(id(who), self.space.space, id_))
    }

    /// Uploads and commits `file` as the writer.
    fn store(&self, file: &Sealed) {
        let granted = self.upload(WRITER, file).unwrap();
        for n in 0..file.hashes.len() as u64 {
            assert_eq!(self.put(&granted, n, file.part(n)), FilePut::Stored);
        }
        self.commit(WRITER, file.id).unwrap();
    }
}

fn granted_parts(granted: &Granted) -> Vec<(u64, u64, [u8; 32])> {
    match granted {
        Granted::Parts(parts) => parts.iter().map(|p| (p.n, p.size, p.hash)).collect(),
        Granted::Stored => panic!("the file is stored"),
    }
}

#[test]
fn an_upload_grants_each_part_fixed_to_its_size_and_hash() {
    let setup = setup();
    let file = Sealed::new(2 * PART + 100, 1);
    let granted = setup.upload(WRITER, &file).unwrap();
    assert_eq!(
        granted_parts(&granted),
        vec![
            (0, PART as u64, file.hashes[0]),
            (1, PART as u64, file.hashes[1]),
            (2, 100, file.hashes[2]),
        ]
    );
}

#[test]
fn a_part_of_another_size_or_hash_is_refused() {
    let setup = setup();
    let file = Sealed::new(1000, 1);
    let granted = setup.upload(WRITER, &file).unwrap();
    assert_eq!(setup.put(&granted, 0, vec![1; 999]), FilePut::WrongSize);
    let mut changed = file.part(0);
    changed[10] ^= 1;
    assert_eq!(setup.put(&granted, 0, changed), FilePut::WrongHash);
    assert_eq!(setup.put(&granted, 0, file.part(0)), FilePut::Stored);
}

#[test]
fn a_part_url_expires_after_15_minutes() {
    let setup = setup();
    let file = Sealed::new(1000, 1);
    let granted = setup.upload(WRITER, &file).unwrap();
    later(PART_URL_VALID_FOR);
    assert_eq!(setup.put(&granted, 0, file.part(0)), FilePut::NotFound);
}

#[test]
fn a_later_call_by_the_same_member_resumes_with_the_parts_still_missing() {
    let setup = setup();
    let file = Sealed::new(2 * PART + 100, 2);
    let granted = setup.upload(WRITER, &file).unwrap();
    assert_eq!(setup.put(&granted, 1, file.part(1)), FilePut::Stored);
    // The connection dropped, and the URLs expired.
    later(PART_URL_VALID_FOR);
    let resumed = setup.upload(WRITER, &file).unwrap();
    let missing: Vec<u64> = granted_parts(&resumed).iter().map(|p| p.0).collect();
    assert_eq!(missing, vec![0, 2]);
    assert_eq!(setup.put(&resumed, 0, file.part(0)), FilePut::Stored);
    assert_eq!(setup.put(&resumed, 2, file.part(2)), FilePut::Stored);
    assert_eq!(setup.commit(WRITER, file.id), Ok(()));
}

#[test]
fn another_member_cannot_take_over_an_upload_begun() {
    let setup = setup();
    let file = Sealed::new(1000, 3);
    setup.upload(WRITER, &file).unwrap();
    assert_eq!(setup.upload(0, &file), Err(ErrorCode::NotAllowed));
}

#[test]
fn only_a_writer_of_the_space_uploads() {
    let setup = setup();
    let file = Sealed::new(1000, 4);
    assert_eq!(setup.upload(READER, &file), Err(ErrorCode::NotMember));
    assert_eq!(setup.upload(STRANGER, &file), Err(ErrorCode::NotMember));
    let unknown = block_on(setup.relay.file_upload(
        id(0),
        Space::with_nonce(0, [0x55; 16]).space,
        file.id,
        file.size(),
        file.hashes.clone(),
    ));
    assert_eq!(unknown, Err(ErrorCode::UnknownSpace));
}

#[test]
fn hashes_that_do_not_make_the_id_or_fit_the_size_are_a_mismatch() {
    let setup = setup();
    let file = Sealed::new(PART + 1, 5);
    let space = setup.space.space;
    let upload = |size: u64, hashes: Vec<[u8; 32]>| {
        block_on(
            setup
                .relay
                .file_upload(id(WRITER), space, file.id, size, hashes),
        )
    };
    let mut other = file.hashes.clone();
    other[1][0] ^= 1;
    assert_eq!(upload(file.size(), other), Err(ErrorCode::FileMismatch));
    // Two hashes for a size of one part, and none at all.
    assert_eq!(
        upload(PART as u64, file.hashes.clone()),
        Err(ErrorCode::FileMismatch)
    );
    assert_eq!(upload(0, vec![]), Err(ErrorCode::FileMismatch));
}

#[test]
fn a_file_above_the_largest_sealed_file_is_too_large() {
    let setup = setup();
    let file = Sealed::new(10, 6);
    let space = setup.space.space;
    let size = largest_sealed_size() + 1;
    let parts = size.div_ceil(PART as u64) as usize;
    let hashes = vec![[0; 32]; parts];
    let refused = block_on(
        setup
            .relay
            .file_upload(id(WRITER), space, file.id, size, hashes),
    );
    assert_eq!(refused, Err(ErrorCode::FileTooLarge));
}

#[test]
fn a_commit_checks_the_parts_and_records_the_file_once() {
    let setup = setup();
    let file = Sealed::new(PART + 10, 7);
    let granted = setup.upload(WRITER, &file).unwrap();
    assert_eq!(setup.put(&granted, 0, file.part(0)), FilePut::Stored);
    // A part is missing: the parts do not make the id.
    assert_eq!(setup.commit(WRITER, file.id), Err(ErrorCode::FileMismatch));
    assert_eq!(setup.put(&granted, 1, file.part(1)), FilePut::Stored);
    assert_eq!(setup.commit(WRITER, file.id), Ok(()));
    // Committing again is no error, and a new upload finds it stored.
    assert_eq!(setup.commit(WRITER, file.id), Ok(()));
    assert_eq!(setup.upload(WRITER, &file), Ok(Granted::Stored));
    assert_eq!(setup.upload(0, &file), Ok(Granted::Stored));
    let stored = block_on(setup.relay.stored_file(setup.space.space, file.id))
        .unwrap()
        .unwrap();
    assert_eq!(stored.size, file.size());
    assert_eq!(stored.uploader, id(WRITER));
    assert_eq!(stored.committed_at, NOW.get());
}

#[test]
fn a_commit_of_nothing_uploaded_is_file_missing() {
    let setup = setup();
    let file = Sealed::new(10, 8);
    assert_eq!(setup.commit(WRITER, file.id), Err(ErrorCode::FileMissing));
    assert_eq!(setup.commit(READER, file.id), Err(ErrorCode::NotMember));
}

#[test]
fn a_current_member_fetches_a_committed_file_by_range() {
    let setup = setup();
    let file = Sealed::new(2 * PART + 100, 9);
    let space = setup.space.space;
    let fetch = |who: u8| block_on(setup.relay.file_fetch(id(who), space, file.id));
    assert_eq!(
        fetch(READER).map(|(_, size)| size),
        Err(ErrorCode::FileMissing)
    );
    setup.store(&file);
    let (token, size) = fetch(READER).unwrap();
    assert_eq!(size, file.size());
    assert_eq!(fetch(STRANGER).map(|(_, s)| s), Err(ErrorCode::NotMember));
    let read =
        |from: u64, to: Option<u64>| block_on(setup.relay.read_file(token, from, to)).unwrap();
    // The whole file, and a range across a part's end.
    assert_eq!(read(0, None), Some((file.bytes.clone(), file.size())));
    let start = PART as u64 - 5;
    let range = &file.bytes[start as usize..start as usize + 10];
    assert_eq!(
        read(start, Some(start + 9)),
        Some((range.to_vec(), file.size()))
    );
    // Up to the end, and a range past it.
    let tail = &file.bytes[file.bytes.len() - 3..];
    assert_eq!(
        read(file.size() - 3, None),
        Some((tail.to_vec(), file.size()))
    );
    assert_eq!(read(file.size(), None), Some((vec![], file.size())));
}

#[test]
fn a_fetch_url_serves_for_5_minutes() {
    let setup = setup();
    let file = Sealed::new(100, 10);
    setup.store(&file);
    let space = setup.space.space;
    let (token, _) = block_on(setup.relay.file_fetch(id(READER), space, file.id)).unwrap();
    later(ncdb_relay::FILE_URL_VALID_FOR);
    assert_eq!(
        block_on(setup.relay.read_file(token, 0, None)).unwrap(),
        None
    );
}

#[test]
fn a_copy_puts_a_committed_file_into_another_space_under_the_same_id() {
    let setup = setup();
    let file = Sealed::new(PART + 10, 11);
    let (from, to) = (setup.space.space, setup.other.space);
    let copy = |who: u8| block_on(setup.relay.file_copy(id(who), from, to, file.id));
    assert_eq!(copy(0), Err(ErrorCode::FileMissing));
    setup.store(&file);
    // The writer of `from` does not belong to `to`.
    assert_eq!(copy(WRITER), Err(ErrorCode::NotMember));
    assert_eq!(copy(0), Ok(()));
    assert_eq!(copy(0), Ok(()), "copying again is no error");
    let (token, size) = block_on(setup.relay.file_fetch(id(0), to, file.id)).unwrap();
    assert_eq!(size, file.size());
    let read = block_on(setup.relay.read_file(token, 0, None)).unwrap();
    assert_eq!(read, Some((file.bytes.clone(), file.size())));
}

#[test]
fn an_upload_never_committed_is_dropped_after_7_days() {
    let setup = setup();
    let file = Sealed::new(1000, 12);
    let granted = setup.upload(WRITER, &file).unwrap();
    assert_eq!(setup.put(&granted, 0, file.part(0)), FilePut::Stored);
    later(ncdb_relay::FILE_UPLOAD_KEPT_FOR);
    // Another upload's call sweeps it; then any writer may begin it anew.
    setup.upload(WRITER, &Sealed::new(10, 13)).unwrap();
    assert_eq!(setup.commit(WRITER, file.id), Err(ErrorCode::FileMissing));
    let again = setup.upload(0, &file).unwrap();
    assert_eq!(granted_parts(&again).len(), 1);
}

#[test]
fn a_paused_upload_is_taken_over_by_another_writer_whose_hashes_give_the_same_id() {
    let setup = setup();
    let file = Sealed::new(PART + 100, 14);
    let first = setup.upload(WRITER, &file).unwrap();
    assert_eq!(setup.put(&first, 0, file.part(0)), FilePut::Stored);
    // Within 10 minutes of its last part, the upload stays its member's.
    later(ncdb_relay::FILE_UPLOAD_PAUSE - 1);
    assert_eq!(setup.upload(0, &file), Err(ErrorCode::NotAllowed));
    later(1);
    let taken = setup.upload(0, &file).unwrap();
    // It begins anew for the other member: every part, and the earlier
    // member's URLs fail.
    let parts: Vec<u64> = granted_parts(&taken).iter().map(|p| p.0).collect();
    assert_eq!(parts, vec![0, 1]);
    assert_eq!(setup.put(&first, 1, file.part(1)), FilePut::NotFound);
    assert_eq!(setup.upload(WRITER, &file), Err(ErrorCode::NotAllowed));
    for n in [0, 1] {
        assert_eq!(setup.put(&taken, n, file.part(n)), FilePut::Stored);
    }
    assert_eq!(setup.commit(0, file.id), Ok(()));
    let stored = block_on(setup.relay.stored_file(setup.space.space, file.id))
        .unwrap()
        .unwrap();
    assert_eq!(stored.uploader, id(0));
}

#[test]
fn an_upload_that_never_received_a_part_pauses_from_when_it_began() {
    let setup = setup();
    let file = Sealed::new(100, 15);
    setup.upload(WRITER, &file).unwrap();
    later(ncdb_relay::FILE_UPLOAD_PAUSE);
    assert!(setup.upload(0, &file).is_ok());
    // A reader still may not.
    later(ncdb_relay::FILE_UPLOAD_PAUSE);
    assert_eq!(setup.upload(READER, &file), Err(ErrorCode::NotMember));
}
