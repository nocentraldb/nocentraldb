//! The backend interface of the spaces' file stores (RFC 0007, "Stored
//! files"; RFC 0022, "At the relay"): what a backend stores for stored
//! files. As for the log, a backend only stores; every check runs in the
//! relay core first, and no backend reads what a file's bytes say.
//!
//! The rules every backend keeps:
//!
//! - **One upload per file and space**: [`FileStore::begin_file_upload`]
//!   records an upload only when none is recorded for the file, and
//!   answers the one that is.
//! - **A commit and its counts are one atomic step**: the file's record,
//!   the end of its upload, the space's stored bytes and the identity's
//!   are written together, and only while the identity's count stays at or
//!   below its limit. A copy is the same step for the target space. A
//!   backend that moves the file's bytes outside that step may fail
//!   between the two: it answers an error and leaves the file recorded and
//!   counted, waiting for its bytes. The next read of the file finishes
//!   it, or takes back the record and both counts; no read answers a file
//!   that still waits.
//! - **A file is recorded once**: committing or copying a file a space's
//!   store already holds changes nothing and counts nothing.
//!
//! The relay keeps these apart from [`RelayStore`], so that a backend that
//! keeps no file store yet still serves everything else.

use std::collections::BTreeMap;
use std::future::Future;

use ncdb_core::ids::{MemberId, SpaceId};

use super::{FileId, RelayStore, StoreError, Token};

/// A committed file of a space's store: its size, which member uploaded
/// it, and when the relay committed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredFile {
    /// The sealed file's size in bytes.
    pub size: u64,
    /// The member whose upload it was.
    pub uploader: MemberId,
    /// When the relay committed it, in milliseconds since the Unix epoch.
    pub committed_at: u64,
}

/// An upload in parts that a member began and has not committed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileUpload {
    /// The member that began it, the only one that may resume it.
    pub member: MemberId,
    /// The sealed file's size in bytes.
    pub size: u64,
    /// Each part's SHA-256 hash, part 0 first, as the member computed them.
    pub hashes: Vec<[u8; 32]>,
    /// When it began, in milliseconds since the Unix epoch.
    pub began_at: u64,
}

/// A part the store holds of an upload: its SHA-256 hash, as the store
/// checked or computed it when the bytes arrived, its size, and when it
/// arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldPart {
    /// The SHA-256 hash of its bytes.
    pub hash: [u8; 32],
    /// Its size in bytes.
    pub size: u64,
    /// When it arrived, in milliseconds since the Unix epoch.
    pub at: u64,
}

/// Whose count of stored bytes a commit or a copy raises, and its limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Charge {
    /// The identity that created the space (RFC 0015, "The account's
    /// identity").
    pub identity: [u8; 32],
    /// The most stored bytes its spaces may hold; none for no limit.
    pub limit: Option<u64>,
}

/// What a commit or a copy recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorded {
    /// The file is in the space's store now, and counted.
    Recorded,
    /// The space's store held it already; nothing changed.
    Held,
    /// It would take the identity's count above its limit; nothing
    /// changed.
    OverLimit,
}

/// What every backend with a file store implements.
pub trait FileStore: RelayStore {
    /// The committed file `id` of `space`'s store, if it holds one.
    fn stored_file(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> impl Future<Output = Result<Option<StoredFile>, StoreError>> + Send;

    /// The upload of `id` into `space`'s store, if one is recorded.
    fn file_upload(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> impl Future<Output = Result<Option<FileUpload>, StoreError>> + Send;

    /// Records `upload` unless an upload of `id` into `space`'s store is
    /// recorded that began after `stale`; the one recorded afterwards. An
    /// upload of `id` begun at or before `stale` is dropped first, with its
    /// parts. A backend may drop other stale uploads and expired URL tokens
    /// here too, or leave them to its own expiry.
    fn begin_file_upload(
        &self,
        space: SpaceId,
        id: FileId,
        upload: FileUpload,
        stale: u64,
    ) -> impl Future<Output = Result<FileUpload, StoreError>> + Send;

    /// Replaces the recorded upload of `id` into `space`'s store by `to`,
    /// without its parts and its URLs, while the recorded one is `from`;
    /// the one recorded afterwards.
    fn take_over_file_upload(
        &self,
        space: SpaceId,
        id: FileId,
        from: &FileUpload,
        to: FileUpload,
    ) -> impl Future<Output = Result<FileUpload, StoreError>> + Send;

    /// The parts of the upload of `id` into `space`'s store whose bytes the
    /// store holds, by number.
    fn held_parts(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> impl Future<Output = Result<BTreeMap<u64, HeldPart>, StoreError>> + Send;

    /// Records the upload of `id` as `file` of `space`'s store, ends the
    /// upload, and adds its size to the space's and `charge`'s counts, in
    /// one atomic step, unless that takes the identity's count above its
    /// limit. On an error the file may stay recorded and counted, waiting
    /// for its bytes, until a read finishes it or takes it back.
    fn commit_file(
        &self,
        space: SpaceId,
        id: FileId,
        file: StoredFile,
        charge: Charge,
    ) -> impl Future<Output = Result<Recorded, StoreError>> + Send;

    /// Copies the committed file `id` of `from`'s store into `to`'s, as
    /// `file`, and counts it for `to` and `charge`, in one atomic step,
    /// unless that takes the identity's count above its limit. On an error
    /// the copy may stay recorded and counted, waiting for its bytes, until
    /// a read finishes it or takes it back.
    fn copy_file(
        &self,
        from: SpaceId,
        to: SpaceId,
        id: FileId,
        file: StoredFile,
        charge: Charge,
    ) -> impl Future<Output = Result<Recorded, StoreError>> + Send;

    /// The stored bytes of the spaces `identity` created.
    fn file_usage(
        &self,
        identity: [u8; 32],
    ) -> impl Future<Output = Result<u64, StoreError>> + Send;

    /// The stored bytes of `space`'s store.
    fn space_file_bytes(
        &self,
        space: SpaceId,
    ) -> impl Future<Output = Result<u64, StoreError>> + Send;

    /// Records the tokens of the part URLs the relay grants for an upload,
    /// `(token, part)`, valid until `expires_at`, for a backend that serves
    /// the URLs itself; a backend whose URLs are presigned records nothing.
    fn grant_parts(
        &self,
        space: SpaceId,
        id: FileId,
        tokens: Vec<(Token, u64)>,
        expires_at: u64,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Records the token of a URL that serves the committed file `id` of
    /// `space` until `expires_at`, for a backend that serves the URL
    /// itself; a backend whose URLs are presigned records nothing.
    fn grant_file(
        &self,
        token: Token,
        space: SpaceId,
        id: FileId,
        expires_at: u64,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

/// Where a part URL's token puts its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartUrl {
    /// The space whose store takes it.
    pub space: SpaceId,
    /// The file.
    pub id: FileId,
    /// The part's number.
    pub n: u64,
    /// When the URL stops taking it.
    pub expires_at: u64,
}

/// The URLs of stored files that a backend with token URLs serves itself:
/// the relay server and the local harness. It holds the parts' bytes.
pub trait FileTokenUrls: FileStore {
    /// Where the part URL of `token` puts its bytes, while it is recorded.
    fn part_url(
        &self,
        token: Token,
    ) -> impl Future<Output = Result<Option<PartUrl>, StoreError>> + Send;

    /// Stores part `n` of the upload of `id` into `space`'s store, whose
    /// hash the core checked, as arrived `at`, while the upload is recorded
    /// and the URL's token still names it; whether it did.
    fn put_part(
        &self,
        token: Token,
        url: PartUrl,
        hash: [u8; 32],
        at: u64,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// The file a file URL's token serves, and when it expires.
    fn file_url(
        &self,
        token: Token,
    ) -> impl Future<Output = Result<Option<(SpaceId, FileId, u64)>, StoreError>> + Send;

    /// Bytes `from` up to `to`, exclusive, of the committed file `id` of
    /// `space`, which the core checked lie within it.
    fn read_file(
        &self,
        space: SpaceId,
        id: FileId,
        from: u64,
        to: u64,
    ) -> impl Future<Output = Result<Vec<u8>, StoreError>> + Send;
}
