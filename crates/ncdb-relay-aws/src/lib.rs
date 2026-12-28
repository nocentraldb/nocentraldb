//! The relay's AWS backend (RFC 0007, "The AWS backend"): DynamoDB and S3
//! behind the relay core's backend interface, [`RelayStore`]. It passes the
//! conformance suite against the AWS Emulator (`tests/conformance.rs`). It
//! does not implement [`TokenUrls`](ncdb_relay::store::TokenUrls): behind
//! API Gateway the URLs of large changes are presigned S3 URLs, so the
//! backend keeps no tokens (NOC-295, NOC-303).
//!
//! The tables and keys are RFC 0007's ("Tables and keys"), each a table of
//! its own whose name [`Names`] gives:
//!
//! - `log`: PK `space`, SK `position`; `change`, `accepted_at`, `author`,
//!   `kind`, `size`, and the frame inline as `frame` or in S3 under
//!   `frame_key`. A control item also holds its position as
//!   `control_position`, the sort key of the global secondary index
//!   [`CONTROLS_INDEX`] on `space`, which therefore holds the control
//!   items alone (NOC-660, `src/controls.rs`).
//! - `changes`: PK `space`, SK `change`; `position`.
//! - `spaces`: PK `space`; `head`. The item with key [`EPOCH_ITEM`] holds
//!   the relay epoch. An item under an account's 32-byte identity holds
//!   its one space as `guest_space`, when the relay does not list it, and
//!   an item under the identity and the byte `s` holds the highest
//!   account key statement number seen for it as `statement` (RFC 0015,
//!   "The account's identity"). An item under the identity and the byte
//!   `a` holds its admission as `until`, `spaces`, `admission_key` and
//!   `created` (RFC 0015, "How the relay takes it"), and, from an
//!   admission of version 2, `file_bytes`. A space's item counts its stored
//!   bytes as `file_bytes`, and an item under the identity and the byte `f`
//!   ([`usage_key`]) counts the stored bytes of the spaces the identity
//!   created, as `file_bytes` (RFC 0015, "Stored file bytes").
//! - `members`: PK `space`, SK `member`; `current`, `state`, and a global
//!   secondary index `by_member` on `member`, sorted by `space`.
//! - `person_keys`: PK `space`, SK `id`; `generation`, `writer`, `wrapped`,
//!   `signature`.
//! - `uploads`: PK `id`; `space`, `member`, `size`, `expires_at`. Its
//!   frame goes straight into S3 under [`upload_key`]. An upload of a
//!   stored file is an item under [`file_upload_key`], with `space`,
//!   `member`, `size`, `hashes` (each part's SHA-256 hash, in order, one
//!   byte string), `began_at`, the S3 multipart upload's `upload_id`, and
//!   `ttl`, 7 days after it began.
//! - `files`: PK `space`, SK `id`; `size`, `uploader`, `committed_at`: a
//!   committed stored file, whose object is in S3 under [`file_key`]
//!   (RFC 0007, "Stored files").
//! - `pairing`: PK `identity`, SK `item`, with the TTL attribute `ttl`: an
//!   account's pairing mailbox (RFC 0019, "In the backend"), laid out in
//!   `src/pairing.rs`.
//!
//! The `connections` table belongs
//! to delivery, not to the backend interface, and comes with it.
//!
//! An append is one `TransactWriteItems`; a frame above [`INLINE_LIMIT`]
//! goes to S3 first, under [`frame_key`], and [`AwsStore::sweep_orphans`]
//! deletes what a failed append left there.
//!
//! The SDK runs on Tokio. Each call of the store runs on the runtime the
//! store was given, so its futures run on any executor, also one without a
//! runtime, as the conformance suite's.
//!
//! **What this does not do.** [`RelayStore::members_of`] reads a global
//! secondary index, which DynamoDB keeps eventually consistent: a
//! membership an append just wrote may be missing from it for a moment.
//! [`RelayStore::read_controls_until`] reads one too, but finds from the
//! control numbers where it lags and reads that range from the log, so it
//! misses no control change (NOC-833 Q1).

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use ncdb_core::ids::{ChangeId, MemberId, SpaceId};
use ncdb_relay::store::pairing::{
    Challenge, Challenged, Close, Lapsed, NewPairing, Opened, Pairing, PairingStore, RequestId,
    StoredRecord,
};
use ncdb_relay::store::{
    AdmissionRecord, Admitted, AppendOutcome, Effect, Entry, Epoch, FileId, MemberRecord, NewEntry,
    PersonKeyId, PersonKeyPut, PersonKeyRecord, Position, PutOutcome, RelayStore, StoreError,
    Upload, UploadId,
};
use tokio::runtime::Handle;

pub use controls::{CONTROLS_INDEX, IndexOutcome, IndexRun};
pub use sweep::{PASS_EVERY, SweepBudget, SweepOutcome, SweepRun};

mod admission;
mod append;
mod controls;
mod files;
mod item;
mod keys;
mod pairing;
mod read;
pub mod schema;
mod statement;
mod sweep;
mod uploads;

/// The largest frame kept inline in its `log` item, in bytes: 8 KiB (RFC
/// 0007, "How large changes go to S3"). A larger frame goes to S3.
pub const INLINE_LIMIT: usize = 8 * 1024;

/// The key of the reserved item in `spaces` that holds the relay epoch. A
/// space id has 16 bytes, so no space has this key.
pub const EPOCH_ITEM: &[u8] = b"epoch";

/// The key of the reserved item in `spaces` that holds where the orphan
/// sweep stands (NOC-293; its place decided by Carsten, 2026-11-13, NOC-306): the 5 bytes
/// `sweep`, which no 16-byte space id, no 32-byte account identity and not
/// [`EPOCH_ITEM`] can be.
pub const SWEEP_ITEM: &[u8] = b"sweep";

/// The key of the reserved item in `spaces` that holds where the backfill
/// of the control-only index stands, and whether it is done (NOC-660): the
/// 5 bytes `index`, which no 16-byte space id, no 32-byte account identity,
/// no identity with its one-byte suffix and neither [`EPOCH_ITEM`] nor
/// [`SWEEP_ITEM`] can be.
pub const INDEX_ITEM: &[u8] = b"index";

/// The S3 key of a frame above [`INLINE_LIMIT`]:
/// `frames/<space id>/<change id>`, each id in lowercase hex.
pub fn frame_key(space: SpaceId, change: ChangeId) -> String {
    format!("frames/{}/{}", item::hex(&space.0), item::hex(&change.0))
}

/// The S3 key of an upload's frame: `uploads/<upload id>`, in lowercase hex.
pub fn upload_key(id: UploadId) -> String {
    format!("uploads/{}", item::hex(&id.0))
}

/// The S3 key of a committed stored file: `files/<space id>/<file id>`, in
/// lowercase hex (RFC 0007, "How stored files go to S3").
pub fn file_key(space: SpaceId, id: FileId) -> String {
    format!("files/{}/{}", item::hex(&space.0), item::hex(&id.0))
}

/// The key of a file upload's item in `uploads`: the space id and the file
/// id, 48 bytes, which no 16-byte upload id of a large change can be.
pub fn file_upload_key(space: SpaceId, id: FileId) -> Vec<u8> {
    let mut key = space.0.to_vec();
    key.extend(id.0);
    key
}

/// The key of an identity's item of stored bytes in `spaces`: its 32 bytes
/// and the byte `f`, 33 bytes, which no space id, guest item, reserved
/// item, statement item (`s`) or admission item (`a`) can be.
pub fn usage_key(identity: [u8; 32]) -> Vec<u8> {
    let mut key = identity.to_vec();
    key.push(b'f');
    key
}

/// The names of the backend's tables and bucket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Names {
    /// The log: one item per change.
    pub log: String,
    /// One item per change id, for "one change id, one position".
    pub changes: String,
    /// One item per space, with its head, and the epoch item.
    pub spaces: String,
    /// The membership table.
    pub members: String,
    /// The person-key store.
    pub person_keys: String,
    /// Uploads that wait to be pushed.
    pub uploads: String,
    /// The accounts' pairing mailboxes.
    pub pairing: String,
    /// The committed files of the spaces' file stores.
    pub files: String,
    /// The bucket of frames above 8 KiB, of uploads and of stored files.
    pub bucket: String,
}

impl Names {
    /// The tables `<prefix>log`, `<prefix>changes`, `<prefix>spaces`,
    /// `<prefix>members`, `<prefix>person-keys`, `<prefix>uploads`,
    /// `<prefix>pairing` and `<prefix>files`, and
    /// the bucket `<prefix>frames`. There is no tokens table: the backend
    /// serves no URLs of its own (NOC-295, NOC-303).
    pub fn with_prefix(prefix: &str) -> Names {
        let name = |table: &str| format!("{prefix}{table}");
        Names {
            log: name("log"),
            changes: name("changes"),
            spaces: name("spaces"),
            members: name("members"),
            person_keys: name("person-keys"),
            uploads: name("uploads"),
            pairing: name("pairing"),
            files: name("files"),
            bucket: name("frames"),
        }
    }
}

/// What every call of a handle shares: its clients and the names.
pub(crate) struct Aws {
    pub db: aws_sdk_dynamodb::Client,
    pub s3: aws_sdk_s3::Client,
    pub names: Names,
    /// Whether this handle saw the backfill of the control-only index
    /// done; it stays done.
    pub indexed: AtomicBool,
    /// What a test watches of the reads of the control-only index.
    pub probe: controls::Probe,
    /// What one `keys` answer's chunk read from the log for the next.
    pub carry: controls::Carry,
}

/// A handle on the AWS backend. Its `Debug` output shows only the names.
#[derive(Clone)]
pub struct AwsStore {
    aws: Arc<Aws>,
    runtime: Handle,
}

impl std::fmt::Debug for AwsStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AwsStore")
            .field("names", &self.aws.names)
            .finish_non_exhaustive()
    }
}

impl AwsStore {
    /// A handle on the tables and bucket `names` gives, through the clients
    /// given, whose calls run on `runtime`.
    pub fn new(
        db: aws_sdk_dynamodb::Client,
        s3: aws_sdk_s3::Client,
        names: Names,
        runtime: Handle,
    ) -> AwsStore {
        AwsStore {
            aws: Arc::new(Aws {
                db,
                s3,
                names,
                indexed: AtomicBool::new(false),
                probe: controls::Probe::default(),
                carry: controls::Carry::default(),
            }),
            runtime,
        }
    }

    /// Runs `call` on the store's runtime once the returned future is
    /// polled, on whatever executor polls it.
    fn run<T, F, C>(
        &self,
        call: C,
    ) -> impl Future<Output = Result<T, StoreError>> + Send + use<T, F, C>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, StoreError>> + Send + 'static,
        C: FnOnce(Arc<Aws>) -> F + Send + 'static,
    {
        let (aws, runtime) = (self.aws.clone(), self.runtime.clone());
        async move {
            match runtime.spawn(call(aws)).await {
                Ok(result) => result,
                Err(_) => Err(StoreError("a call of the AWS backend stopped".into())),
            }
        }
    }

    /// Deletes every object under `frames/` that no change holds and that
    /// was last modified before `cutoff`, in milliseconds since the Unix
    /// epoch: the orphans of appends whose transaction failed after their
    /// frame was written (RFC 0007, "How large changes go to S3"). A daily
    /// sweep passes a cutoff a day ago, so it never deletes the frame of an
    /// append still in flight. Returns how many objects it deleted.
    pub fn sweep_orphans(
        &self,
        cutoff: u64,
    ) -> impl Future<Output = Result<u32, StoreError>> + Send + use<> {
        self.run(move |aws| async move { append::sweep_orphans(&aws, cutoff).await })
    }

    /// One bounded run of the sweep at `now`, in milliseconds since the Unix
    /// epoch: it continues where the last run stopped, deletes the orphans
    /// last modified before `cutoff` until `budget` is spent, and stores
    /// where it got to (NOC-293). A pass that completed less than
    /// [`PASS_EVERY`] ago is not started again: the run is
    /// [`SweepOutcome::Skipped`].
    pub fn sweep_orphans_run(
        &self,
        cutoff: u64,
        now: u64,
        budget: SweepBudget,
    ) -> impl Future<Output = Result<SweepRun, StoreError>> + Send + use<> {
        self.run(move |aws| async move { sweep::run(&aws, cutoff, now, budget).await })
    }

    /// For tests: runs `hook` between the two reads of the control-only
    /// index, when the first showed the index lags (NOC-833 Q1).
    #[doc(hidden)]
    pub fn on_index_retry<F>(&self, hook: F)
    where
        F: Fn() -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync + 'static,
    {
        self.aws.probe.set_hook(Arc::new(hook));
    }

    /// For tests: how often a read of the control-only index read the
    /// index a second time.
    #[doc(hidden)]
    pub fn index_retries(&self) -> u64 {
        self.aws.probe.retries()
    }

    /// For tests: how many ranges of the log a read of the control-only
    /// index read to fill a gap the index left.
    #[doc(hidden)]
    pub fn log_range_reads(&self) -> u64 {
        self.aws.probe.log_reads()
    }

    /// For tests: how many control entries those log ranges returned.
    #[doc(hidden)]
    pub fn log_entries_read(&self) -> u64 {
        self.aws.probe.log_entries()
    }

    /// For tests: how many `log` items the reads of the log scanned, which
    /// DynamoDB bills whether a filter returns them or not.
    #[doc(hidden)]
    pub fn log_items_scanned(&self) -> u64 {
        self.aws.probe.log_scanned()
    }

    /// One bounded run of the backfill of the control-only index
    /// (NOC-660): it continues where the last run stopped, gives the
    /// control items of `log` written before the index their
    /// `control_position` until `budget` is spent, and stores where it got
    /// to. Once a run completes, `keys` reads through the index.
    pub fn index_controls_run(
        &self,
        budget: SweepBudget,
    ) -> impl Future<Output = Result<IndexRun, StoreError>> + Send + use<> {
        self.run(move |aws| async move { controls::run(&aws, budget).await })
    }
}

impl RelayStore for AwsStore {
    fn append(
        &self,
        space: SpaceId,
        expected_head: Position,
        entries: Vec<NewEntry>,
        effects: Vec<Effect>,
    ) -> impl Future<Output = Result<AppendOutcome, StoreError>> + Send {
        self.run(move |aws| async move {
            append::append(&aws, space, expected_head, entries, effects).await
        })
    }

    fn read(
        &self,
        space: SpaceId,
        after: Position,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<Entry>, StoreError>> + Send {
        self.run(move |aws| async move {
            read::read(&aws, space, after, limit, read::Filter::All).await
        })
    }

    fn read_controls(
        &self,
        space: SpaceId,
        after: Position,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<Entry>, StoreError>> + Send {
        self.run(move |aws| async move {
            if controls::indexed(&aws).await? {
                return controls::read_after(&aws, space, after, limit).await;
            }
            read::read(&aws, space, after, limit, read::Filter::Controls).await
        })
    }

    fn read_controls_until(
        &self,
        space: SpaceId,
        after: Position,
        until: Position,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<Entry>, StoreError>> + Send {
        self.run(move |aws| async move {
            if controls::indexed(&aws).await? {
                return controls::read_until(&aws, space, after, until, limit).await;
            }
            read::read(
                &aws,
                space,
                after,
                limit,
                read::Filter::ControlsUntil(until),
            )
            .await
        })
    }

    fn read_bounded(
        &self,
        space: SpaceId,
        after: Position,
        limit: u32,
        max_bytes: u64,
    ) -> impl Future<Output = Result<Vec<Entry>, StoreError>> + Send {
        self.run(move |aws| async move {
            read::read(&aws, space, after, limit, read::Filter::Bytes(max_bytes)).await
        })
    }

    fn head(
        &self,
        space: SpaceId,
    ) -> impl Future<Output = Result<Option<Position>, StoreError>> + Send {
        self.run(move |aws| async move { append::head(&aws, space).await })
    }

    fn find(
        &self,
        space: SpaceId,
        change: ChangeId,
    ) -> impl Future<Output = Result<Option<Position>, StoreError>> + Send {
        self.run(move |aws| async move { append::find(&aws, space, change).await })
    }

    fn member(
        &self,
        space: SpaceId,
        member: MemberId,
    ) -> impl Future<Output = Result<Option<MemberRecord>, StoreError>> + Send {
        self.run(move |aws| async move { keys::member(&aws, space, member).await })
    }

    fn statement(
        &self,
        identity: [u8; 32],
    ) -> impl Future<Output = Result<Option<u64>, StoreError>> + Send {
        self.run(move |aws| async move { statement::statement(&aws, identity).await })
    }

    fn admit(
        &self,
        identity: [u8; 32],
        admitted: Admitted,
    ) -> impl Future<Output = Result<(), StoreError>> + Send {
        self.run(move |aws| async move { admission::admit(&aws, identity, admitted).await })
    }

    fn admission(
        &self,
        identity: [u8; 32],
    ) -> impl Future<Output = Result<Option<AdmissionRecord>, StoreError>> + Send {
        self.run(move |aws| async move { admission::admission(&aws, identity).await })
    }

    fn members_of(
        &self,
        member: MemberId,
    ) -> impl Future<Output = Result<Vec<SpaceId>, StoreError>> + Send {
        self.run(move |aws| async move { keys::members_of(&aws, member).await })
    }

    fn person_keys(
        &self,
        space: SpaceId,
    ) -> impl Future<Output = Result<Vec<PersonKeyRecord>, StoreError>> + Send {
        self.run(move |aws| async move { keys::person_keys(&aws, space).await })
    }

    fn person_key_spaces(
        &self,
        after: Option<SpaceId>,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<SpaceId>, StoreError>> + Send {
        self.run(move |aws| async move { keys::person_key_spaces(&aws, after, limit).await })
    }

    fn person_keys_after(
        &self,
        space: SpaceId,
        after: Option<PersonKeyId>,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<PersonKeyRecord>, StoreError>> + Send {
        self.run(move |aws| async move { keys::person_keys_after(&aws, space, after, limit).await })
    }

    fn person_keys_of(
        &self,
        space: SpaceId,
        ids: Vec<PersonKeyId>,
    ) -> impl Future<Output = Result<Vec<PersonKeyRecord>, StoreError>> + Send {
        self.run(move |aws| async move { keys::person_keys_of(&aws, space, ids).await })
    }

    fn put_person_keys(
        &self,
        space: SpaceId,
        puts: Vec<PersonKeyPut>,
    ) -> impl Future<Output = Result<PutOutcome, StoreError>> + Send {
        self.run(move |aws| async move { keys::put_person_keys(&aws, space, puts).await })
    }

    fn delete_person_keys(
        &self,
        space: SpaceId,
        ids: Vec<PersonKeyId>,
    ) -> impl Future<Output = Result<(), StoreError>> + Send {
        self.run(move |aws| async move { keys::delete_person_keys(&aws, space, ids).await })
    }

    fn epoch(&self) -> impl Future<Output = Result<Epoch, StoreError>> + Send {
        self.run(move |aws| async move { keys::epoch(&aws).await })
    }

    fn new_epoch(&self) -> impl Future<Output = Result<Epoch, StoreError>> + Send {
        self.run(move |aws| async move { keys::new_epoch(&aws).await })
    }

    fn begin_upload(
        &self,
        upload: Upload,
        now: u64,
    ) -> impl Future<Output = Result<(), StoreError>> + Send {
        self.run(move |aws| async move { uploads::begin_upload(&aws, upload, now).await })
    }

    fn take_upload(
        &self,
        space: SpaceId,
        member: MemberId,
        id: UploadId,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send {
        self.run(move |aws| async move { uploads::take_upload(&aws, space, member, id).await })
    }
}

impl PairingStore for AwsStore {
    fn mailbox_record(
        &self,
        identity: [u8; 32],
    ) -> impl Future<Output = Result<Option<StoredRecord>, StoreError>> + Send {
        self.run(move |aws| async move { pairing::mailbox_record(&aws, identity).await })
    }

    fn put_mailbox_record(
        &self,
        identity: [u8; 32],
        record: StoredRecord,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send {
        self.run(
            move |aws| async move { pairing::put_mailbox_record(&aws, identity, record).await },
        )
    }

    fn open_pairing(
        &self,
        new: NewPairing,
        now: u64,
    ) -> impl Future<Output = Result<Opened, StoreError>> + Send {
        self.run(move |aws| async move { pairing::open_pairing(&aws, new, now).await })
    }

    fn pairing(
        &self,
        id: RequestId,
        now: u64,
    ) -> impl Future<Output = Result<Option<Pairing>, StoreError>> + Send {
        self.run(move |aws| async move { pairing::pairing_of(&aws, id, now).await })
    }

    fn open_requests(
        &self,
        identity: [u8; 32],
        now: u64,
    ) -> impl Future<Output = Result<Vec<Pairing>, StoreError>> + Send {
        self.run(move |aws| async move { pairing::open_requests(&aws, identity, now).await })
    }

    fn challenge_request(
        &self,
        id: RequestId,
        identity: [u8; 32],
        challenge: Challenge,
        now: u64,
    ) -> impl Future<Output = Result<Challenged, StoreError>> + Send {
        self.run(move |aws| async move {
            pairing::challenge_request(&aws, id, identity, challenge, now).await
        })
    }

    fn close_request(
        &self,
        id: RequestId,
        identity: [u8; 32],
        by: MemberId,
        close: Close,
        now: u64,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send {
        self.run(move |aws| async move {
            pairing::close_request(&aws, id, identity, by, close, now).await
        })
    }

    fn answer_wait(
        &self,
        identity: [u8; 32],
        member: MemberId,
        sealed: Vec<u8>,
        now: u64,
    ) -> impl Future<Output = Result<Option<RequestId>, StoreError>> + Send {
        self.run(move |aws| async move {
            pairing::answer_wait(&aws, identity, member, sealed, now).await
        })
    }

    fn withdraw(
        &self,
        id: RequestId,
        member: MemberId,
        now: u64,
    ) -> impl Future<Output = Result<Option<Pairing>, StoreError>> + Send {
        self.run(move |aws| async move { pairing::withdraw(&aws, id, member, now).await })
    }

    fn sweep_pairings(
        &self,
        now: u64,
    ) -> impl Future<Output = Result<Vec<Lapsed>, StoreError>> + Send {
        self.run(move |aws| async move { pairing::sweep(&aws, now).await })
    }

    fn sweep_mailbox(
        &self,
        identity: [u8; 32],
        now: u64,
    ) -> impl Future<Output = Result<Vec<Lapsed>, StoreError>> + Send {
        self.run(move |aws| async move { pairing::sweep_mailbox(&aws, identity, now).await })
    }
}
