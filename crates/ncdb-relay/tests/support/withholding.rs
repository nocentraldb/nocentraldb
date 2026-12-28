//! A store whose `read_controls_until` withholds the control entries at
//! the positions a test hides, while every other read sees them: what a
//! relay that holds a control change back from a `keys` answer does
//! (GENESIS.md, "It can also withhold changes").

use std::collections::BTreeSet;
use std::sync::Mutex;

use ncdb_core::ids::{ChangeId, MemberId, SpaceId};
use ncdb_relay::store::{
    AdmissionRecord, Admitted, AppendOutcome, Effect, Entry, Epoch, MemberRecord, NewEntry,
    PersonKeyId, PersonKeyPut, PersonKeyRecord, Position, PutOutcome, RelayStore, StoreError,
    Token, TokenUrls, Upload, UploadId,
};

/// Passes every call to `inner`, but `read_controls_until` leaves out the
/// hidden positions.
pub struct Withholding<S> {
    inner: S,
    hidden: Mutex<BTreeSet<Position>>,
}

impl<S> Withholding<S> {
    pub fn new(inner: S, hidden: impl IntoIterator<Item = Position>) -> Withholding<S> {
        Withholding {
            inner,
            hidden: Mutex::new(hidden.into_iter().collect()),
        }
    }
}

impl<S: RelayStore> RelayStore for Withholding<S> {
    async fn append(
        &self,
        space: SpaceId,
        expected_head: Position,
        entries: Vec<NewEntry>,
        effects: Vec<Effect>,
    ) -> Result<AppendOutcome, StoreError> {
        self.inner
            .append(space, expected_head, entries, effects)
            .await
    }

    async fn read(
        &self,
        space: SpaceId,
        after: Position,
        limit: u32,
    ) -> Result<Vec<Entry>, StoreError> {
        self.inner.read(space, after, limit).await
    }

    async fn read_controls(
        &self,
        space: SpaceId,
        after: Position,
        limit: u32,
    ) -> Result<Vec<Entry>, StoreError> {
        self.inner.read_controls(space, after, limit).await
    }

    async fn read_controls_until(
        &self,
        space: SpaceId,
        after: Position,
        until: Position,
        limit: u32,
    ) -> Result<Vec<Entry>, StoreError> {
        let hidden = self.hidden.lock().expect("the hidden positions").clone();
        let read = self
            .inner
            .read_controls_until(space, after, until, limit)
            .await?;
        Ok(read
            .into_iter()
            .filter(|entry| !hidden.contains(&entry.position))
            .collect())
    }

    async fn read_bounded(
        &self,
        space: SpaceId,
        after: Position,
        limit: u32,
        max_bytes: u64,
    ) -> Result<Vec<Entry>, StoreError> {
        self.inner
            .read_bounded(space, after, limit, max_bytes)
            .await
    }

    async fn head(&self, space: SpaceId) -> Result<Option<Position>, StoreError> {
        self.inner.head(space).await
    }

    async fn find(&self, space: SpaceId, change: ChangeId) -> Result<Option<Position>, StoreError> {
        self.inner.find(space, change).await
    }

    async fn member(
        &self,
        space: SpaceId,
        member: MemberId,
    ) -> Result<Option<MemberRecord>, StoreError> {
        self.inner.member(space, member).await
    }

    async fn members_of(&self, member: MemberId) -> Result<Vec<SpaceId>, StoreError> {
        self.inner.members_of(member).await
    }

    async fn statement(&self, identity: [u8; 32]) -> Result<Option<u64>, StoreError> {
        self.inner.statement(identity).await
    }

    async fn admit(&self, identity: [u8; 32], admitted: Admitted) -> Result<(), StoreError> {
        self.inner.admit(identity, admitted).await
    }

    async fn admission(&self, identity: [u8; 32]) -> Result<Option<AdmissionRecord>, StoreError> {
        self.inner.admission(identity).await
    }

    async fn person_keys(&self, space: SpaceId) -> Result<Vec<PersonKeyRecord>, StoreError> {
        self.inner.person_keys(space).await
    }

    async fn person_key_spaces(
        &self,
        after: Option<SpaceId>,
        limit: u32,
    ) -> Result<Vec<SpaceId>, StoreError> {
        self.inner.person_key_spaces(after, limit).await
    }

    async fn person_keys_after(
        &self,
        space: SpaceId,
        after: Option<PersonKeyId>,
        limit: u32,
    ) -> Result<Vec<PersonKeyRecord>, StoreError> {
        self.inner.person_keys_after(space, after, limit).await
    }

    async fn person_keys_of(
        &self,
        space: SpaceId,
        ids: Vec<PersonKeyId>,
    ) -> Result<Vec<PersonKeyRecord>, StoreError> {
        self.inner.person_keys_of(space, ids).await
    }

    async fn put_person_keys(
        &self,
        space: SpaceId,
        puts: Vec<PersonKeyPut>,
    ) -> Result<PutOutcome, StoreError> {
        self.inner.put_person_keys(space, puts).await
    }

    async fn delete_person_keys(
        &self,
        space: SpaceId,
        ids: Vec<PersonKeyId>,
    ) -> Result<(), StoreError> {
        self.inner.delete_person_keys(space, ids).await
    }

    async fn epoch(&self) -> Result<Epoch, StoreError> {
        self.inner.epoch().await
    }

    async fn new_epoch(&self) -> Result<Epoch, StoreError> {
        self.inner.new_epoch().await
    }

    async fn begin_upload(&self, upload: Upload, now: u64) -> Result<(), StoreError> {
        self.inner.begin_upload(upload, now).await
    }

    async fn take_upload(
        &self,
        space: SpaceId,
        member: MemberId,
        id: UploadId,
    ) -> Result<Option<Vec<u8>>, StoreError> {
        self.inner.take_upload(space, member, id).await
    }
}

impl<S: TokenUrls> TokenUrls for Withholding<S> {
    async fn upload(&self, token: Token) -> Result<Option<(Upload, bool)>, StoreError> {
        self.inner.upload(token).await
    }

    async fn fill_upload(&self, token: Token, frame: Vec<u8>) -> Result<bool, StoreError> {
        self.inner.fill_upload(token, frame).await
    }

    async fn begin_download(
        &self,
        token: Token,
        space: SpaceId,
        position: Position,
        expires_at: u64,
        now: u64,
    ) -> Result<(), StoreError> {
        self.inner
            .begin_download(token, space, position, expires_at, now)
            .await
    }

    async fn download(&self, token: Token) -> Result<Option<(SpaceId, Position, u64)>, StoreError> {
        self.inner.download(token).await
    }
}
