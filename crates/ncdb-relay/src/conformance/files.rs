//! The suite's rules for the spaces' file stores (RFC 0007, "Stored
//! files"; NOC-852), against [`FileStore`]: an upload is recorded once per
//! file and space; a commit that succeeds records the file, ends its
//! upload and counts it for the space and the identity in one step, and
//! only within the identity's limit, even when two commits race (one that
//! fails may leave the file recorded and counted, waiting for its bytes,
//! until a read finishes it or takes it back); a file is recorded once;
//! a copy records the file in the other space and counts it there; an
//! upload begun long ago gives way to a new one; a resumed upload holds the
//! parts put before; an upload is taken over only from the
//! upload recorded, and starts without parts. The spaces exist, as the relay checks
//! before it reaches the store, and the store holds every part of an upload
//! before the suite commits it, as the relay checks too: a member puts each
//! part through its URL, which the suite does through
//! [`FileBackend::put_part`]. A backend that keeps a file store implements
//! [`FileBackend`] and calls
//! [`file_conformance_suite!`](crate::file_conformance_suite).

use std::thread;

use ncdb_core::ids::{MemberId, SpaceId};
use sha2::{Digest, Sha256};

use super::{Backend, append, block_on, entry, space};
use crate::store::file::{
    Charge, FileStore, FileTokenUrls, FileUpload, PartUrl, Recorded, StoredFile,
};
use crate::store::{FileId, Token};

/// A backend under the file suite: it takes a part's bytes as a member's
/// part URL would.
pub trait FileBackend: Backend
where
    Self::Store: FileStore,
{
    /// Puts `bytes` as part `n` of the recorded upload of `id` into
    /// `space`'s store, as the part's URL takes them.
    fn put_part(&self, store: &Self::Store, space: SpaceId, id: FileId, n: u64, bytes: Vec<u8>);
}

/// [`FileBackend::put_part`] for a backend that serves its part URLs
/// itself: it grants the part a token and puts the bytes through it.
pub fn put_through_token<S: FileTokenUrls>(
    store: &S,
    space: SpaceId,
    id: FileId,
    n: u64,
    bytes: Vec<u8>,
) {
    let mut token = Sha256::new();
    token.update(space.0);
    token.update(id.0);
    token.update(n.to_be_bytes());
    let token = Token(token.finalize().into());
    let expires_at = u64::MAX / 2;
    block_on(store.grant_parts(space, id, vec![(token, n)], expires_at)).unwrap();
    let url = PartUrl {
        space,
        id,
        n,
        expires_at,
    };
    let hash = Sha256::digest(&bytes).into();
    assert!(block_on(store.put_part(token, url, hash, 1_000, bytes)).unwrap());
}

/// Writes one `#[test]` per rule of the file store, as
/// [`conformance_suite!`](crate::conformance_suite) does for the log.
#[macro_export]
macro_rules! file_conformance_suite {
    ($fresh:path) => {
        $crate::file_conformance_suite!(@list $fresh; #[test]);
    };
    ($fresh:path, ignore = $reason:literal) => {
        $crate::file_conformance_suite!(@list $fresh; #[test] #[ignore = $reason]);
    };
    (@list $fresh:path; $($attr:tt)*) => {
        $crate::conformance_suite!(@tests $fresh; [$($attr)*];
            an_upload_is_recorded_once_per_file_and_space,
            a_commit_records_the_file_ends_its_upload_and_counts_it,
            a_commit_above_the_limit_changes_nothing,
            a_file_is_recorded_once,
            a_copy_records_the_file_in_the_other_space_and_counts_it_there,
            concurrent_commits_do_not_exceed_the_limit,
            an_upload_begun_long_ago_gives_way_to_a_new_one,
            a_resumed_upload_holds_the_parts_put_before,
            an_upload_is_taken_over_only_from_the_upload_recorded,
        );
    };
}

const IDENTITY: [u8; 32] = [0x49; 32];

fn file(n: u8) -> FileId {
    FileId([n; 32])
}

/// The bytes of the one part of an upload of `member`: `size` bytes of
/// `member`. The suite's files are smaller than a part.
fn bytes(member: u8, size: u64) -> Vec<u8> {
    vec![member; size as usize]
}

fn upload(member: u8, size: u64, began_at: u64) -> FileUpload {
    FileUpload {
        member: MemberId([member; 32]),
        size,
        hashes: vec![Sha256::digest(bytes(member, size)).into()],
        began_at,
    }
}

/// Begins the upload of `id` into `space` by member 1 and puts its part.
fn uploaded<B: FileBackend>(backend: &B, store: &B::Store, space: SpaceId, id: FileId, size: u64)
where
    B::Store: FileStore,
{
    block_on(store.begin_file_upload(space, id, upload(1, size, 10), 0)).unwrap();
    backend.put_part(store, space, id, 0, bytes(1, size));
}

fn stored(size: u64) -> StoredFile {
    StoredFile {
        size,
        uploader: MemberId([1; 32]),
        committed_at: 1_000,
    }
}

/// A handle on a backend that holds spaces 1 and 2.
fn with_spaces<B: Backend>(backend: &B) -> B::Store {
    let store = backend.connect();
    append(&store, space(1), 0, vec![entry(1)]);
    append(&store, space(2), 0, vec![entry(2)]);
    store
}

fn charge(limit: Option<u64>) -> Charge {
    Charge {
        identity: IDENTITY,
        limit,
    }
}

pub fn an_upload_is_recorded_once_per_file_and_space<B: FileBackend>(backend: &B)
where
    B::Store: FileStore,
{
    let store = with_spaces(backend);
    let first = upload(1, 100, 10);
    let begun = block_on(store.begin_file_upload(space(1), file(1), first.clone(), 0));
    assert_eq!(begun.unwrap(), first);
    let again = block_on(store.begin_file_upload(space(1), file(1), upload(2, 100, 20), 0));
    assert_eq!(again.unwrap(), first, "the first upload stays");
    let other = block_on(store.begin_file_upload(space(2), file(1), upload(2, 100, 20), 0));
    assert_eq!(
        other.unwrap(),
        upload(2, 100, 20),
        "another space has its own"
    );
    let fresh = backend.connect();
    assert_eq!(
        block_on(fresh.file_upload(space(1), file(1))).unwrap(),
        Some(first)
    );
    assert_eq!(
        block_on(fresh.file_upload(space(1), file(2))).unwrap(),
        None
    );
}

pub fn a_commit_records_the_file_ends_its_upload_and_counts_it<B: FileBackend>(backend: &B)
where
    B::Store: FileStore,
{
    let store = with_spaces(backend);
    uploaded(backend, &store, space(1), file(1), 100);
    let recorded = block_on(store.commit_file(space(1), file(1), stored(100), charge(None)));
    assert_eq!(recorded.unwrap(), Recorded::Recorded);
    let fresh = backend.connect();
    assert_eq!(
        block_on(fresh.stored_file(space(1), file(1))).unwrap(),
        Some(stored(100))
    );
    assert_eq!(
        block_on(fresh.file_upload(space(1), file(1))).unwrap(),
        None
    );
    assert_eq!(block_on(fresh.space_file_bytes(space(1))).unwrap(), 100);
    assert_eq!(block_on(fresh.file_usage(IDENTITY)).unwrap(), 100);
    assert_eq!(block_on(fresh.file_usage([0x50; 32])).unwrap(), 0);
    assert_eq!(
        block_on(fresh.stored_file(space(2), file(1))).unwrap(),
        None
    );
}

pub fn a_commit_above_the_limit_changes_nothing<B: FileBackend>(backend: &B)
where
    B::Store: FileStore,
{
    let store = with_spaces(backend);
    let commit = |n: u8, size: u64| {
        uploaded(backend, &store, space(1), file(n), size);
        block_on(store.commit_file(space(1), file(n), stored(size), charge(Some(150)))).unwrap()
    };
    assert_eq!(commit(1, 100), Recorded::Recorded);
    assert_eq!(commit(2, 51), Recorded::OverLimit);
    assert_eq!(commit(3, 50), Recorded::Recorded, "up to the limit holds");
    let fresh = backend.connect();
    assert_eq!(
        block_on(fresh.stored_file(space(1), file(2))).unwrap(),
        None
    );
    assert!(
        block_on(fresh.file_upload(space(1), file(2)))
            .unwrap()
            .is_some()
    );
    assert_eq!(block_on(fresh.file_usage(IDENTITY)).unwrap(), 150);
    assert_eq!(block_on(fresh.space_file_bytes(space(1))).unwrap(), 150);
}

pub fn a_file_is_recorded_once<B: FileBackend>(backend: &B)
where
    B::Store: FileStore,
{
    let store = with_spaces(backend);
    uploaded(backend, &store, space(1), file(1), 100);
    let first = block_on(store.commit_file(space(1), file(1), stored(100), charge(None)));
    assert_eq!(first.unwrap(), Recorded::Recorded);
    let again = block_on(store.commit_file(space(1), file(1), stored(100), charge(None)));
    assert_eq!(again.unwrap(), Recorded::Held);
    assert_eq!(block_on(store.file_usage(IDENTITY)).unwrap(), 100);
}

pub fn a_copy_records_the_file_in_the_other_space_and_counts_it_there<B: FileBackend>(backend: &B)
where
    B::Store: FileStore,
{
    let store = with_spaces(backend);
    uploaded(backend, &store, space(1), file(1), 100);
    block_on(store.commit_file(space(1), file(1), stored(100), charge(None))).unwrap();
    let other = Charge {
        identity: [0x50; 32],
        limit: Some(150),
    };
    let copied = block_on(store.copy_file(space(1), space(2), file(1), stored(100), other));
    assert_eq!(copied.unwrap(), Recorded::Recorded);
    let again = block_on(store.copy_file(space(1), space(2), file(1), stored(100), other));
    assert_eq!(again.unwrap(), Recorded::Held);
    let fresh = backend.connect();
    assert_eq!(
        block_on(fresh.stored_file(space(2), file(1))).unwrap(),
        Some(stored(100))
    );
    assert_eq!(block_on(fresh.file_usage([0x50; 32])).unwrap(), 100);
    assert_eq!(block_on(fresh.file_usage(IDENTITY)).unwrap(), 100);
    // Above the target identity's limit, the copy changes nothing.
    uploaded(backend, &store, space(1), file(2), 60);
    block_on(store.commit_file(space(1), file(2), stored(60), charge(None))).unwrap();
    let over = block_on(store.copy_file(space(1), space(2), file(2), stored(60), other));
    assert_eq!(over.unwrap(), Recorded::OverLimit);
    assert_eq!(
        block_on(fresh.stored_file(space(2), file(2))).unwrap(),
        None
    );
}

pub fn concurrent_commits_do_not_exceed_the_limit<B: FileBackend>(backend: &B)
where
    B::Store: FileStore,
{
    let store = with_spaces(backend);
    for n in 1..=4 {
        uploaded(backend, &store, space(1), file(n), 100);
    }
    let outcomes: Vec<Recorded> = thread::scope(|scope| {
        let racers: Vec<_> = (1..=4u8)
            .map(|n| {
                let store = backend.connect();
                scope.spawn(move || {
                    let commit =
                        store.commit_file(space(1), file(n), stored(100), charge(Some(250)));
                    block_on(commit).unwrap()
                })
            })
            .collect();
        racers.into_iter().map(|r| r.join().unwrap()).collect()
    });
    let held = outcomes
        .iter()
        .filter(|o| **o == Recorded::Recorded)
        .count();
    assert_eq!(held, 2, "{outcomes:?}");
    assert_eq!(block_on(store.file_usage(IDENTITY)).unwrap(), 200);
}

pub fn an_upload_begun_long_ago_gives_way_to_a_new_one<B: FileBackend>(backend: &B)
where
    B::Store: FileStore,
{
    let store = with_spaces(backend);
    block_on(store.begin_file_upload(space(1), file(1), upload(1, 100, 10), 0)).unwrap();
    backend.put_part(&store, space(1), file(1), 0, bytes(1, 100));
    block_on(store.begin_file_upload(space(1), file(2), upload(1, 100, 30), 0)).unwrap();
    // Beginning the file again once its upload is stale starts anew,
    // without the stale upload's parts; an upload that is not stale stays.
    let again = block_on(store.begin_file_upload(space(1), file(1), upload(2, 100, 40), 10));
    assert_eq!(again.unwrap(), upload(2, 100, 40));
    let kept = block_on(store.begin_file_upload(space(1), file(2), upload(2, 100, 40), 10));
    assert_eq!(kept.unwrap(), upload(1, 100, 30));
    let fresh = backend.connect();
    assert_eq!(
        block_on(fresh.file_upload(space(1), file(1))).unwrap(),
        Some(upload(2, 100, 40))
    );
    assert!(
        block_on(fresh.held_parts(space(1), file(1)))
            .unwrap()
            .is_empty()
    );
}

/// RFC 0022, "Testing": an upload broken off and resumed. The parts the
/// member put before the break are held, each with its hash and size, so
/// that the relay grants only the others.
pub fn a_resumed_upload_holds_the_parts_put_before<B: FileBackend>(backend: &B)
where
    B::Store: FileStore,
{
    let store = with_spaces(backend);
    let parts: Vec<Vec<u8>> = (0..4u8).map(|n| vec![n; 50 + usize::from(n)]).collect();
    let resumed = FileUpload {
        member: MemberId([1; 32]),
        size: parts.iter().map(|part| part.len() as u64).sum(),
        hashes: parts
            .iter()
            .map(|part| Sha256::digest(part).into())
            .collect(),
        began_at: 10,
    };
    block_on(store.begin_file_upload(space(1), file(1), resumed.clone(), 0)).unwrap();
    for n in [0, 2] {
        backend.put_part(&store, space(1), file(1), n, parts[n as usize].clone());
    }
    // The member comes back and begins again: the same upload, its parts.
    let fresh = backend.connect();
    let again = block_on(fresh.begin_file_upload(space(1), file(1), resumed.clone(), 0));
    assert_eq!(again.unwrap(), resumed);
    let held = block_on(fresh.held_parts(space(1), file(1))).unwrap();
    assert_eq!(held.keys().copied().collect::<Vec<_>>(), [0, 2]);
    for (n, part) in &held {
        assert_eq!(part.hash, resumed.hashes[*n as usize]);
        assert_eq!(part.size, parts[*n as usize].len() as u64);
    }
}

pub fn an_upload_is_taken_over_only_from_the_upload_recorded<B: FileBackend>(backend: &B)
where
    B::Store: FileStore,
{
    let store = with_spaces(backend);
    let first = upload(1, 100, 10);
    block_on(store.begin_file_upload(space(1), file(1), first.clone(), 0)).unwrap();
    backend.put_part(&store, space(1), file(1), 0, bytes(1, 100));
    assert_eq!(
        block_on(store.held_parts(space(1), file(1))).unwrap().len(),
        1
    );
    let second = upload(2, 100, 20);
    let taken = block_on(store.take_over_file_upload(space(1), file(1), &first, second.clone()));
    assert_eq!(taken.unwrap(), second);
    // A takeover from an upload no longer recorded changes nothing.
    let third = upload(3, 100, 30);
    let stale = block_on(store.take_over_file_upload(space(1), file(1), &first, third));
    assert_eq!(stale.unwrap(), second);
    let fresh = backend.connect();
    assert_eq!(
        block_on(fresh.file_upload(space(1), file(1))).unwrap(),
        Some(second)
    );
    assert!(
        block_on(fresh.held_parts(space(1), file(1)))
            .unwrap()
            .is_empty()
    );
}
