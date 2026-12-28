//! The backend interface of RFC 0007 ("The backend interface"): what every
//! relay backend implements. A backend only stores. It never checks a
//! signature, a membership rule or a frame; the relay core ([`crate::Relay`])
//! calls it only after every check has passed.
//!
//! The rules every backend keeps, which [`crate::conformance`] tests:
//!
//! - **Dense positions**, without a gap and without a position used twice:
//!   an append is conditional on the head.
//! - **One change id, one position**: the check for a duplicate and the
//!   append are one atomic step.
//! - **An append and its effects are atomic.**
//! - **An account the relay does not list creates one space**: the check
//!   that it has none and the record of this one are part of the append.
//! - **A person-key put is conditional on the stored generation**: the
//!   check that every record still replaces the generation the core
//!   checked it against and the write are one atomic step.
//! - **Exact bytes**: a frame comes back byte for byte.
//! - **Read your writes**, also through another handle on the same storage.
//! - **A new epoch after any loss.**
//! - **An upload is filled once and taken once**, each one atomic step,
//!   and taken only by its member in its space (RFC 0007, "Large changes").

use std::fmt;
use std::future::Future;

pub mod file;
pub mod pairing;

use ncdb_core::change::Kind;
use ncdb_core::ids::{ChangeId, MemberId, SpaceId};

/// A relay position: 1, 2, 3, ... per space, in the order the relay
/// accepted the changes (RFC 0002). 0 is the head of an empty log.
pub type Position = u64;

/// The relay epoch: a random id of the relay's current history. Positions
/// are valid only within one epoch.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Epoch(pub [u8; 16]);

/// The id of a person key in one space: 16 random bytes (RFC 0003).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PersonKeyId(pub [u8; 16]);

/// The id of an upload, which a push names (RFC 0007, "Large changes"):
/// 16 random bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct UploadId(pub [u8; 16]);

/// The secret of an upload or download URL: 32 random bytes. Whoever holds
/// it may fill the upload, or read the entry's frame.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Token(pub [u8; 32]);

/// A stored file's id: SHA-256 over its parts' hashes (RFC 0022, "Format
/// of a sealed file"). It names the file in a space's file store.
pub use ncdb_core::sealed_file::FileId;

/// An upload a member began (RFC 0007, "Large changes").
#[derive(Clone, PartialEq, Eq)]
pub struct Upload {
    /// The id its push names.
    pub id: UploadId,
    /// The secret of its URL.
    pub token: Token,
    /// The space it was begun in.
    pub space: SpaceId,
    /// The member that began it, the only one that may push it.
    pub member: MemberId,
    /// The declared size of its frame, in bytes.
    pub size: u64,
    /// When its URL stops taking the frame, in milliseconds since the Unix
    /// epoch.
    pub expires_at: u64,
}

/// How long a backend keeps an upload after its URL expired, in
/// milliseconds: a frame filled in time may still be pushed within it.
pub const UPLOAD_KEPT_AFTER_EXPIRY: u64 = 24 * 60 * 60 * 1000;

/// A change the core appends: what the relay knows of it besides its frame.
#[derive(Clone, PartialEq, Eq)]
pub struct NewEntry {
    /// The change id, computed from the frame.
    pub change: ChangeId,
    /// The relay's clock when it appended the change, in milliseconds since
    /// the Unix epoch. A diagnostic only (RFC 0002).
    pub accepted_at: u64,
    /// The author's member id, from the header.
    pub author: MemberId,
    /// Sealed or control, from the header.
    pub kind: Kind,
    /// The frame, exactly as the member sent it.
    pub frame: Vec<u8>,
}

/// An entry of a space's log.
#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    /// Its position in the space's log.
    pub position: Position,
    /// The change id.
    pub change: ChangeId,
    /// When the relay appended it.
    pub accepted_at: u64,
    /// The author's member id.
    pub author: MemberId,
    /// Sealed or control.
    pub kind: Kind,
    /// The frame, byte for byte as it was appended.
    pub frame: Vec<u8>,
}

/// One member's row in a space's membership table: whether it is a current
/// member, and its state as the core encodes it (its public keys and
/// certificate, its grants with their from generations, its revocations with
/// their cutoffs). The backend stores the state as opaque bytes;
/// [`crate::record`] reads and writes them.
#[derive(Clone, PartialEq, Eq)]
pub struct MemberRecord {
    /// The member.
    pub member: MemberId,
    /// Whether it is a current member: [`RelayStore::members_of`] lists only
    /// the spaces it currently belongs to.
    pub current: bool,
    /// The encoded state.
    pub state: Vec<u8>,
}

/// What an append changes besides the log, in the same atomic step.
#[derive(Clone, PartialEq, Eq)]
pub enum Effect {
    /// Writes a member's row of the space's membership table, replacing the
    /// row it had.
    Member(MemberRecord),
    /// Records that the account, by its identity (the recovery key, or the
    /// account key of an account without one; RFC 0015, "The account's
    /// identity"), created this space as the one space an account the
    /// relay does not list may create (RFC 0007, "Who may create a space";
    /// Carsten, 2026-11-12, NOC-286). It
    /// holds only if the account has no such space yet; otherwise nothing
    /// of the append is applied, and the append is
    /// [`AppendOutcome::GuestSpaceTaken`].
    GuestSpace([u8; 32]),
    /// Raises the highest account key statement number the relay has seen
    /// for the identity, the recovery key, to `number` (RFC 0015, "The
    /// account's identity"). It never lowers the stored number and never
    /// keeps the append from holding.
    Statement {
        /// The recovery key the statement names.
        identity: [u8; 32],
        /// The statement's number.
        number: u64,
    },
    /// Records that the identity created this space under its admission
    /// (RFC 0015, "How the relay takes it"): raises its count of spaces
    /// created by one. It holds only if the identity has an admission whose
    /// count is below its spaces; otherwise nothing of the append is
    /// applied, and the append is [`AppendOutcome::AdmissionSpent`]. Whether
    /// the admission lapsed is the core's to check before.
    AdmittedSpace([u8; 32]),
}

/// What `admit` records for an identity (RFC 0015, "How the relay takes
/// it"): the admission's until and spaces, in version 2 its file limit,
/// and the admission key that signed it, so an operator finds what a key
/// admitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Admitted {
    /// When the admission lapses, in Unix seconds.
    pub until: u64,
    /// How many spaces the identity may create.
    pub spaces: u64,
    /// The admission key that signed it.
    pub key: [u8; 32],
    /// How many bytes of stored files the identity's spaces may hold, from
    /// an admission of version 2; none from version 1 (RFC 0015, "Stored
    /// file bytes").
    pub file_bytes: Option<u64>,
}

/// An identity's admission as the relay holds it: what the latest `admit`
/// recorded, and the spaces the identity created under its admissions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdmissionRecord {
    /// When the admission lapses, in Unix seconds.
    pub until: u64,
    /// How many spaces the identity may create.
    pub spaces: u64,
    /// The admission key that signed it.
    pub key: [u8; 32],
    /// The latest admission's file limit, if it set one.
    pub file_bytes: Option<u64>,
    /// How many spaces the identity created under its admissions.
    pub created: u64,
}

/// A person-key record (RFC 0003, "Person-key record"): opaque wrapped bytes and the
/// fields outside the wrapping.
#[derive(Clone, PartialEq, Eq)]
pub struct PersonKeyRecord {
    /// The person key it wraps.
    pub id: PersonKeyId,
    /// The generation the record is wrapped under.
    pub generation: u64,
    /// The member that wrote it.
    pub writer: MemberId,
    /// The wrapped key, which the relay cannot open.
    pub wrapped: Vec<u8>,
    /// The writer's signature over the record.
    pub signature: Vec<u8>,
}

/// A person-key record to store, and the generation of the stored record
/// it replaces, which the core checked it against: none when no record of
/// its id is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonKeyPut {
    /// The record.
    pub record: PersonKeyRecord,
    /// The generation of the record it replaces, if any.
    pub replaces: Option<u64>,
}

/// What a put of person-key records did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutOutcome {
    /// Every record is stored.
    Stored,
    /// Another put got there first: the record of this id is not the one a
    /// put replaces. Nothing was stored.
    Moved {
        /// The person key whose stored record moved.
        id: PersonKeyId,
        /// The generation of its stored record, if any.
        stored: Option<u64>,
    },
}

/// What an append did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppendOutcome {
    /// The entries now sit at the positions after the expected head, up to
    /// this new head.
    Appended {
        /// The space's head after the append.
        head: Position,
    },
    /// Another append got there first: the space's head is this, not the
    /// expected one. Nothing was appended.
    HeadMoved(Position),
    /// A change id of the entries is already in the space's log, at this
    /// position. Nothing was appended.
    Duplicate {
        /// The change already held.
        change: ChangeId,
        /// Its position.
        position: Position,
    },
    /// The account of an [`Effect::GuestSpace`] already created its one
    /// space. Nothing was appended.
    GuestSpaceTaken,
    /// The identity of an [`Effect::AdmittedSpace`] has no admission, or
    /// created its admission's spaces already. Nothing was appended.
    AdmissionSpent,
}

/// A backend that failed or timed out. Nothing was appended. Its detail
/// names what failed, never a frame or a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreError(pub String);

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the relay backend failed: {}", self.0)
    }
}

impl std::error::Error for StoreError {}

/// What every relay backend implements: SQLite, Postgres, DynamoDB with S3.
/// The relay core calls it only after every check has passed.
///
/// The methods are asynchronous, as RFC 0007 draws them, and their futures
/// are `Send`, so a server can run them on any thread.
pub trait RelayStore: Send + Sync {
    /// Appends `entries` at positions head + 1, head + 2, ... if and only if
    /// the space's head is still `expected_head`, and applies `effects` in
    /// the same atomic step: rows of the membership table, the one space of
    /// an account the relay does not list, the identity's highest statement
    /// number and the identity's count of spaces created under its
    /// admission ([`Effect`]). Deleting a person-key record is not one of
    /// them; the core requests it once the shred entry is appended and
    /// accepted ([`RelayStore::delete_person_keys`]). An append at head 0 to
    /// a space the relay does not hold creates it. A change id already in
    /// the space's log is never appended twice.
    fn append(
        &self,
        space: SpaceId,
        expected_head: Position,
        entries: Vec<NewEntry>,
        effects: Vec<Effect>,
    ) -> impl Future<Output = Result<AppendOutcome, StoreError>> + Send;

    /// The entries after `after`, in position order, at most `limit`.
    fn read(
        &self,
        space: SpaceId,
        after: Position,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<Entry>, StoreError>> + Send;

    /// The space's control entries after `after`, in position order, at
    /// most `limit`. It never loads the frame of a sealed entry, so the core
    /// resolves a space's membership without loading its large changes.
    fn read_controls(
        &self,
        space: SpaceId,
        after: Position,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<Entry>, StoreError>> + Send;

    /// As [`RelayStore::read_controls`], but it reads no entry past
    /// `until`: the log's range `(after, until]` bounds what one call reads,
    /// whatever share of it is control entries, so that one answer to
    /// `keys` stays within its time limits (RFC 0007, "Keys and the
    /// person-key store"). Only `keys` reads it, and a backend may serve it
    /// from an index of the control entries that lags behind the log for a
    /// moment, as DynamoDB's does (RFC 0007, "Joining a space"): it may then
    /// leave out an entry an append has just written. Nothing the core
    /// checks rests on it.
    fn read_controls_until(
        &self,
        space: SpaceId,
        after: Position,
        until: Position,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<Entry>, StoreError>> + Send;

    /// As [`RelayStore::read`], but it stops before the frames it returns
    /// add up to more than `max_bytes`; the first entry after `after` comes
    /// whatever its size. It loads no frame it does not return.
    fn read_bounded(
        &self,
        space: SpaceId,
        after: Position,
        limit: u32,
        max_bytes: u64,
    ) -> impl Future<Output = Result<Vec<Entry>, StoreError>> + Send;

    /// The head of the space's log, or none if the relay holds no such space.
    fn head(
        &self,
        space: SpaceId,
    ) -> impl Future<Output = Result<Option<Position>, StoreError>> + Send;

    /// The position of a change id in the space's log, if it is there.
    fn find(
        &self,
        space: SpaceId,
        change: ChangeId,
    ) -> impl Future<Output = Result<Option<Position>, StoreError>> + Send;

    /// A member's row of the space's membership table. Written only through
    /// [`Effect::Member`].
    fn member(
        &self,
        space: SpaceId,
        member: MemberId,
    ) -> impl Future<Output = Result<Option<MemberRecord>, StoreError>> + Send;

    /// The highest account key statement number the relay has seen for
    /// the identity, the recovery key, if any (RFC 0015, "The account's
    /// identity"). Written only through [`Effect::Statement`].
    fn statement(
        &self,
        identity: [u8; 32],
    ) -> impl Future<Output = Result<Option<u64>, StoreError>> + Send;

    /// Records an admission for `identity`, replacing the until, spaces,
    /// key and file limit of an earlier one and keeping its count of spaces
    /// created (RFC
    /// 0015, "How the relay takes it"; Carsten, 2026-11-23, NOC-493). A new identity starts at a count of 0.
    fn admit(
        &self,
        identity: [u8; 32],
        admitted: Admitted,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// The identity's admission, if `admit` recorded one. Its count rises
    /// only through [`Effect::AdmittedSpace`].
    fn admission(
        &self,
        identity: [u8; 32],
    ) -> impl Future<Output = Result<Option<AdmissionRecord>, StoreError>> + Send;

    /// The spaces the member currently belongs to, in id order.
    fn members_of(
        &self,
        member: MemberId,
    ) -> impl Future<Output = Result<Vec<SpaceId>, StoreError>> + Send;

    /// The space's person-key records, in person-key id order.
    fn person_keys(
        &self,
        space: SpaceId,
    ) -> impl Future<Output = Result<Vec<PersonKeyRecord>, StoreError>> + Send;

    /// The spaces that hold at least one person-key record, in space id
    /// order, each once: those after `after`, at most `limit`. A restore
    /// re-applies the shreds of these spaces' logs, since only a stored
    /// record can survive a shred (RFC 0007, "Restores and the relay
    /// epoch"; NOC-890).
    fn person_key_spaces(
        &self,
        after: Option<SpaceId>,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<SpaceId>, StoreError>> + Send;

    /// At most `limit` of the space's person-key records, in person-key id
    /// order, after `after` or from the first: one page of `person-keys`
    /// (RFC 0007, "Pages of person-key records"; NOC-1025). A backend
    /// overrides it so that its cost follows `limit`, not the persons of
    /// the space, as SQLite and AWS do; this default reads every record
    /// through [`RelayStore::person_keys`], so a backend written before
    /// pages keeps working.
    fn person_keys_after(
        &self,
        space: SpaceId,
        after: Option<PersonKeyId>,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<PersonKeyRecord>, StoreError>> + Send {
        async move {
            let records = self.person_keys(space).await?;
            Ok(records
                .into_iter()
                .filter(|record| after.is_none_or(|after| record.id > after))
                .take(limit as usize)
                .collect())
        }
    }

    /// The stored records of the person-key ids `ids` in `space`, in
    /// person-key id order, each once: an id without a stored record has
    /// none. It reads those records alone, so its cost follows `ids`, not
    /// the persons of the space (NOC-435).
    fn person_keys_of(
        &self,
        space: SpaceId,
        ids: Vec<PersonKeyId>,
    ) -> impl Future<Output = Result<Vec<PersonKeyRecord>, StoreError>> + Send;

    /// Stores records the core has matched to their person-key entries,
    /// each replacing the record of its person-key id, if and only if every
    /// put still replaces the generation it names, and nothing otherwise:
    /// one atomic step. The puts apply in order, so a later put of one id
    /// replaces the generation of the earlier. There is no delete request:
    /// a record goes only through [`RelayStore::delete_person_keys`] once
    /// the relay accepted its shred entry (RFC 0008, "A shred is final when
    /// accepted").
    fn put_person_keys(
        &self,
        space: SpaceId,
        puts: Vec<PersonKeyPut>,
    ) -> impl Future<Output = Result<PutOutcome, StoreError>> + Send;

    /// Deletes the person-key records of shred entries the relay accepted.
    fn delete_person_keys(
        &self,
        space: SpaceId,
        ids: Vec<PersonKeyId>,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// The relay epoch.
    fn epoch(&self) -> impl Future<Output = Result<Epoch, StoreError>> + Send;

    /// Draws a new relay epoch, which a restore must do before the relay
    /// serves any request.
    fn new_epoch(&self) -> impl Future<Output = Result<Epoch, StoreError>> + Send;

    /// Stores a new, unfilled upload. In the same call, it deletes every
    /// upload whose URL expired [`UPLOAD_KEPT_AFTER_EXPIRY`] or longer
    /// before `now`, filled or not. A backend with [`TokenUrls`] also
    /// deletes every download token that expired at or before `now`.
    fn begin_upload(
        &self,
        upload: Upload,
        now: u64,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Deletes a filled upload that `member` began in `space`, and returns
    /// its frame: one atomic step, so a frame is taken once. None, and
    /// nothing deleted, for an upload not filled, of another member or
    /// space, or unknown.
    fn take_upload(
        &self,
        space: SpaceId,
        member: MemberId,
        id: UploadId,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send;
}

/// A backend that serves the URLs of large changes itself, by token: the
/// relay server's and the local harness's SQLite backend (RFC 0007, "Large
/// changes"). A backend whose URLs come from elsewhere, such as the AWS
/// backend's presigned S3 URLs, implements only [`RelayStore`] and keeps no
/// tokens (NOC-295, NOC-303).
///
/// Its [`RelayStore::begin_upload`] also keeps the upload's token, and
/// also deletes every download token that expired at or before `now`.
pub trait TokenUrls: RelayStore {
    /// The upload of a URL's token, and whether it is filled.
    fn upload(
        &self,
        token: Token,
    ) -> impl Future<Output = Result<Option<(Upload, bool)>, StoreError>> + Send;

    /// Stores the frame of an upload if and only if it is not filled yet:
    /// one atomic step. Whether it stored it.
    fn fill_upload(
        &self,
        token: Token,
        frame: Vec<u8>,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Stores a download token for the entry at `position` of `space`,
    /// valid until `expires_at`, and sweeps as [`RelayStore::begin_upload`]
    /// does.
    fn begin_download(
        &self,
        token: Token,
        space: SpaceId,
        position: Position,
        expires_at: u64,
        now: u64,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// The entry a download token names, and when the token expires.
    fn download(
        &self,
        token: Token,
    ) -> impl Future<Output = Result<Option<(SpaceId, Position, u64)>, StoreError>> + Send;
}

/// Debug output shows ids, positions, sizes and kinds: never a frame, a
/// member state or a wrapped key (GENESIS.md, "Never write content, keys or
/// personal fields into logs").
mod debug {
    use super::*;

    fn hex(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
        bytes.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }

    impl fmt::Debug for Epoch {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("Epoch(")?;
            hex(f, &self.0)?;
            f.write_str(")")
        }
    }

    impl fmt::Debug for PersonKeyId {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("PersonKeyId(")?;
            hex(f, &self.0)?;
            f.write_str(")")
        }
    }

    impl fmt::Debug for UploadId {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("UploadId(")?;
            hex(f, &self.0)?;
            f.write_str(")")
        }
    }

    /// A token is a secret: its debug output shows none of it.
    impl fmt::Debug for Token {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("Token(..)")
        }
    }

    impl fmt::Debug for Upload {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("Upload")
                .field("id", &self.id)
                .field("space", &self.space)
                .field("member", &self.member)
                .field("size", &self.size)
                .field("expires_at", &self.expires_at)
                .finish_non_exhaustive()
        }
    }

    impl fmt::Debug for NewEntry {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("NewEntry")
                .field("change", &self.change)
                .field("accepted_at", &self.accepted_at)
                .field("author", &self.author)
                .field("kind", &self.kind)
                .field("frame_len", &self.frame.len())
                .finish()
        }
    }

    impl fmt::Debug for Entry {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("Entry")
                .field("position", &self.position)
                .field("change", &self.change)
                .field("accepted_at", &self.accepted_at)
                .field("author", &self.author)
                .field("kind", &self.kind)
                .field("frame_len", &self.frame.len())
                .finish()
        }
    }

    impl fmt::Debug for MemberRecord {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("MemberRecord")
                .field("member", &self.member)
                .field("current", &self.current)
                .field("state_len", &self.state.len())
                .finish()
        }
    }

    impl fmt::Debug for Effect {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Effect::Member(record) => f.debug_tuple("Member").field(record).finish(),
                Effect::GuestSpace(account) => {
                    f.write_str("GuestSpace(")?;
                    hex(f, account)?;
                    f.write_str(")")
                }
                Effect::Statement { identity, number } => {
                    f.write_str("Statement(")?;
                    hex(f, identity)?;
                    write!(f, ", {number})")
                }
                Effect::AdmittedSpace(identity) => {
                    f.write_str("AdmittedSpace(")?;
                    hex(f, identity)?;
                    f.write_str(")")
                }
            }
        }
    }

    impl fmt::Debug for PersonKeyRecord {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("PersonKeyRecord")
                .field("id", &self.id)
                .field("generation", &self.generation)
                .field("writer", &self.writer)
                .field("wrapped_len", &self.wrapped.len())
                .finish_non_exhaustive()
        }
    }
}
