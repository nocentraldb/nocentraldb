//! Stored files (RFC 0007, "Stored files"; RFC 0022, "At the relay"): the
//! checks of `file-upload`, `file-commit`, `file-fetch` and `file-copy`,
//! and the file limit of RFC 0015 ("Stored file bytes"). The relay never
//! reads what a file's bytes say: it checks each part's SHA-256 hash
//! against the one the member announced, and the file id from the parts'
//! hashes (RFC 0022, "Format of a sealed file").
//!
//! - An upload needs a writer of the space, by the membership table. The
//!   first call records its member, size and parts' hashes, which must make
//!   the id and fit the size, and grants each part a URL valid for 15
//!   minutes; a later call by the same member grants only the parts the
//!   store does not hold yet. Another member's call is `not_allowed`, until
//!   the upload has received no part for 10 minutes: then that member
//!   takes it over, and it begins anew without the earlier parts.
//! - A commit needs a writer; it checks that the store holds every part
//!   and that their hashes make the id, and records the file, counted
//!   against the limit of the identity that created the space.
//! - A fetch needs a current member, any role, and grants a URL valid for
//!   5 minutes. A copy needs a current member of the one space and a
//!   writer of the other, and counts the file for the other.
//! - An identity's limit is its admission's `fileBytes`, or else the
//!   operator's ([`Config::file_bytes`](crate::Config)); with neither there
//!   is none. A commit or a copy above it is `file_quota`; nothing else is.
//!
//! Choices inside the core (NOC-852): a recorded admission sets the limit
//! whether or not it lapsed, since its lapse only ends new spaces; and a
//! commit needs a writer of the space, not the upload's own member.

use ncdb_core::change::Change;
use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_core::membership::{ControlBody, Entry, Role};
use ncdb_core::sealed_file::{self, FileId, PART};
use sha2::{Digest, Sha256};

use crate::error::ErrorCode;
use crate::record;
use crate::relay::{Relay, control_body, identity};
use crate::store::file::{Charge, FileStore, FileTokenUrls, FileUpload, Recorded, StoredFile};
use crate::store::{StoreError, Token};

/// How long a part URL takes its part: 15 minutes (RFC 0022).
pub const PART_URL_VALID_FOR: u64 = 15 * 60 * 1000;

/// How long a file URL serves its file: 5 minutes (RFC 0022).
pub const FILE_URL_VALID_FOR: u64 = 5 * 60 * 1000;

/// How long an upload never committed is kept: 7 days (RFC 0022).
pub const FILE_UPLOAD_KEPT_FOR: u64 = 7 * 24 * 60 * 60 * 1000;

/// How long an upload receives no part before another writer whose hashes
/// give the same id may take it over: 10 minutes (pm, 2026-12-14,
/// NOC-852).
pub const FILE_UPLOAD_PAUSE: u64 = 10 * 60 * 1000;

/// What `file-upload` grants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Granted {
    /// The space's store holds the file already.
    Stored,
    /// The parts the store does not hold yet, each with its URL's token.
    Parts(Vec<GrantedPart>),
}

/// A part a URL takes: its number, size and SHA-256 hash, which the URL
/// fixes, and the token of a URL the relay serves itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrantedPart {
    /// The part's number, from 0.
    pub n: u64,
    /// Its size in bytes.
    pub size: u64,
    /// The SHA-256 hash of its bytes.
    pub hash: [u8; 32],
    /// The token of its URL, where the deployment serves part URLs itself.
    pub token: Token,
}

/// What a part URL answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilePut {
    /// The part is stored.
    Stored,
    /// No upload takes a part under this token: unknown, expired, or its
    /// upload is gone.
    NotFound,
    /// The bytes are not of the part's size. Nothing was stored.
    WrongSize,
    /// The bytes do not hash to the part's hash. Nothing was stored.
    WrongHash,
}

/// The size of part `n` of a sealed file of `size` bytes.
fn part_size(size: u64, n: u64) -> u64 {
    (size - n * PART as u64).min(PART as u64)
}

fn random<const N: usize>() -> Result<[u8; N], ErrorCode> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| ErrorCode::Unavailable)?;
    Ok(bytes)
}

impl<S: FileStore> Relay<S> {
    /// `file-upload`: begins or resumes the upload of a sealed file of
    /// `size` bytes whose parts hash to `hashes` into `space`'s store.
    pub async fn file_upload(
        &self,
        member: MemberId,
        space: SpaceId,
        id: FileId,
        size: u64,
        hashes: Vec<[u8; 32]>,
    ) -> Result<Granted, ErrorCode> {
        if size > sealed_file::largest_sealed_size() {
            return Err(ErrorCode::FileTooLarge);
        }
        if size == 0
            || hashes.len() as u64 != size.div_ceil(PART as u64)
            || sealed_file::file_id(&hashes) != id
        {
            return Err(ErrorCode::FileMismatch);
        }
        self.check_role(member, space, Role::Writer).await?;
        if self.store().stored_file(space, id).await?.is_some() {
            return Ok(Granted::Stored);
        }
        let now = self.now();
        let upload = FileUpload {
            member,
            size,
            hashes,
            began_at: now,
        };
        let stale = now.saturating_sub(FILE_UPLOAD_KEPT_FOR);
        let mut recorded = self
            .store()
            .begin_file_upload(space, id, upload.clone(), stale)
            .await?;
        if recorded.member != member {
            let held = self.store().held_parts(space, id).await?;
            let last = held.values().map(|part| part.at).max();
            let last = last.unwrap_or(0).max(recorded.began_at);
            if now < last.saturating_add(FILE_UPLOAD_PAUSE) {
                return Err(ErrorCode::NotAllowed);
            }
            recorded = self
                .store()
                .take_over_file_upload(space, id, &recorded, upload)
                .await?;
            if recorded.member != member {
                return Err(ErrorCode::NotAllowed);
            }
        }
        if recorded.size != size {
            return Err(ErrorCode::FileMismatch);
        }
        let held = self.store().held_parts(space, id).await?;
        let mut parts = Vec::new();
        for (n, hash) in (0..).zip(recorded.hashes) {
            if held.get(&n).is_some_and(|part| part.hash == hash) {
                continue;
            }
            let size = part_size(size, n);
            let token = Token(random()?);
            parts.push(GrantedPart {
                n,
                size,
                hash,
                token,
            });
        }
        let tokens = parts.iter().map(|part| (part.token, part.n)).collect();
        let expires_at = now.saturating_add(PART_URL_VALID_FOR);
        self.store()
            .grant_parts(space, id, tokens, expires_at)
            .await?;
        Ok(Granted::Parts(parts))
    }

    /// `file-commit`: records the upload of `id` as a file of `space`'s
    /// store once the store holds every part and their hashes make the id.
    pub async fn file_commit(
        &self,
        member: MemberId,
        space: SpaceId,
        id: FileId,
    ) -> Result<(), ErrorCode> {
        self.check_role(member, space, Role::Writer).await?;
        if self.store().stored_file(space, id).await?.is_some() {
            return Ok(());
        }
        let Some(upload) = self.store().file_upload(space, id).await? else {
            return Err(ErrorCode::FileMissing);
        };
        let held = self.store().held_parts(space, id).await?;
        let count = upload.hashes.len() as u64;
        let mut hashes = Vec::with_capacity(upload.hashes.len());
        for n in 0..count {
            match held.get(&n) {
                Some(part) if part.size == part_size(upload.size, n) => hashes.push(part.hash),
                _ => return Err(ErrorCode::FileMismatch),
            }
        }
        if held.len() as u64 != count || sealed_file::file_id(&hashes) != id {
            return Err(ErrorCode::FileMismatch);
        }
        let file = StoredFile {
            size: upload.size,
            uploader: upload.member,
            committed_at: self.now(),
        };
        let charge = self.charge(space).await?;
        match self.store().commit_file(space, id, file, charge).await? {
            Recorded::Recorded | Recorded::Held => Ok(()),
            Recorded::OverLimit => Err(ErrorCode::FileQuota),
        }
    }

    /// `file-fetch`: the token of a URL that serves the committed file `id`
    /// of `space` for 5 minutes, and the file's size.
    pub async fn file_fetch(
        &self,
        member: MemberId,
        space: SpaceId,
        id: FileId,
    ) -> Result<(Token, u64), ErrorCode> {
        self.check_uploader(member, space).await?;
        let Some(file) = self.store().stored_file(space, id).await? else {
            return Err(ErrorCode::FileMissing);
        };
        let token = Token(random()?);
        let expires_at = self.now().saturating_add(FILE_URL_VALID_FOR);
        self.store()
            .grant_file(token, space, id, expires_at)
            .await?;
        Ok((token, file.size))
    }

    /// `file-copy`: copies the committed file `id` of `from`'s store into
    /// `to`'s, counted for `to`.
    pub async fn file_copy(
        &self,
        member: MemberId,
        from: SpaceId,
        to: SpaceId,
        id: FileId,
    ) -> Result<(), ErrorCode> {
        self.check_uploader(member, from).await?;
        self.check_role(member, to, Role::Writer).await?;
        let Some(file) = self.store().stored_file(from, id).await? else {
            return Err(ErrorCode::FileMissing);
        };
        if self.store().stored_file(to, id).await?.is_some() {
            return Ok(());
        }
        let copied = StoredFile {
            committed_at: self.now(),
            ..file
        };
        let charge = self.charge(to).await?;
        match self.store().copy_file(from, to, id, copied, charge).await? {
            Recorded::Recorded | Recorded::Held => Ok(()),
            Recorded::OverLimit => Err(ErrorCode::FileQuota),
        }
    }

    /// The committed file `id` of `space`'s store, for the operator.
    pub async fn stored_file(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> Result<Option<StoredFile>, StoreError> {
        self.store().stored_file(space, id).await
    }

    /// The stored bytes of the spaces `identity` created, which the relay
    /// reports to its operator (RFC 0015, "Stored file bytes").
    pub async fn file_usage(&self, identity: [u8; 32]) -> Result<u64, StoreError> {
        self.store().file_usage(identity).await
    }

    /// The stored bytes of `space`'s store.
    pub async fn space_file_bytes(&self, space: SpaceId) -> Result<u64, StoreError> {
        self.store().space_file_bytes(space).await
    }

    /// Whose count a file in `space` raises: the identity that created the
    /// space, by its genesis, and that identity's limit.
    async fn charge(&self, space: SpaceId) -> Result<Charge, ErrorCode> {
        let first = self.store().read_controls(space, 0, 1).await?;
        let genesis = first.first().ok_or(ErrorCode::UnknownSpace)?;
        let change = Change::decode(&genesis.frame).map_err(|_| ErrorCode::Unavailable)?;
        let ControlBody {
            entry: Entry::Genesis(genesis),
            ..
        } = control_body(&change)?
        else {
            return Err(ErrorCode::Unavailable);
        };
        let identity = identity(&genesis.certificate);
        let admitted = self.store().admission(identity).await?;
        let limit = admitted
            .and_then(|record| record.file_bytes)
            .or(self.config().file_bytes);
        Ok(Charge { identity, limit })
    }

    /// The member's role in `space` is at least `role`: unknown space when
    /// the relay holds none, else not a member.
    async fn check_role(
        &self,
        member: MemberId,
        space: SpaceId,
        role: Role,
    ) -> Result<(), ErrorCode> {
        if self.store().head(space).await?.is_none() {
            return Err(ErrorCode::UnknownSpace);
        }
        let Some(row) = self.store().member(space, member).await? else {
            return Err(ErrorCode::NotMember);
        };
        if !row.current {
            return Err(ErrorCode::NotMember);
        }
        let row = record::decode(&row).map_err(|_| ErrorCode::Unavailable)?;
        if row.state.role < Some(role) {
            return Err(ErrorCode::NotMember);
        }
        Ok(())
    }
}

/// The URLs of stored files that a backend with token URLs serves itself.
impl<S: FileTokenUrls> Relay<S> {
    /// Puts a part through its URL's token: the bytes must be of the
    /// part's size and hash to its hash, while the URL is valid and the
    /// upload recorded.
    pub async fn put_part(&self, token: Token, bytes: Vec<u8>) -> Result<FilePut, StoreError> {
        let Some((url, size, hash)) = self.part_wanted(token).await? else {
            return Ok(FilePut::NotFound);
        };
        if bytes.len() as u64 != size {
            return Ok(FilePut::WrongSize);
        }
        if <[u8; 32]>::from(Sha256::digest(&bytes)) != hash {
            return Ok(FilePut::WrongHash);
        }
        let now = self.now();
        let stored = self.store().put_part(token, url, hash, now, bytes).await?;
        Ok(if stored {
            FilePut::Stored
        } else {
            FilePut::NotFound
        })
    }

    /// The size and SHA-256 hash a part URL takes, if it takes one now: a
    /// server checks them before it reads the body.
    pub async fn part_takes(&self, token: Token) -> Result<Option<(u64, [u8; 32])>, StoreError> {
        Ok(self
            .part_wanted(token)
            .await?
            .map(|(_, size, hash)| (size, hash)))
    }

    async fn part_wanted(
        &self,
        token: Token,
    ) -> Result<Option<(crate::store::file::PartUrl, u64, [u8; 32])>, StoreError> {
        let Some(url) = self.store().part_url(token).await? else {
            return Ok(None);
        };
        if self.now() >= url.expires_at {
            return Ok(None);
        }
        let Some(upload) = self.store().file_upload(url.space, url.id).await? else {
            return Ok(None);
        };
        let Some(hash) = upload.hashes.get(url.n as usize) else {
            return Ok(None);
        };
        Ok(Some((url, part_size(upload.size, url.n), *hash)))
    }

    /// Bytes `from` up to `to`, inclusive, of the file a file URL's token
    /// serves, as an HTTP range names them, with the file's size; to its
    /// end without `to`. None when the token is unknown or expired. A range
    /// that starts at or after the end is empty.
    pub async fn read_file(
        &self,
        token: Token,
        from: u64,
        to: Option<u64>,
    ) -> Result<Option<(Vec<u8>, u64)>, StoreError> {
        let Some((space, id, expires_at)) = self.store().file_url(token).await? else {
            return Ok(None);
        };
        if self.now() >= expires_at {
            return Ok(None);
        }
        let Some(file) = self.store().stored_file(space, id).await? else {
            return Ok(None);
        };
        let end = to.map_or(file.size, |to| to.saturating_add(1).min(file.size));
        if from >= end {
            return Ok(Some((Vec::new(), file.size)));
        }
        let bytes = self.store().read_file(space, id, from, end).await?;
        Ok(Some((bytes, file.size)))
    }
}
