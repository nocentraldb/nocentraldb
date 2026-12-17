//! The person-key store (RFC 0007, "Keys and the person-key store"): a
//! member reads and puts the space's person-key records, which the relay
//! accepts only as "What the relay checks" says. The `keys` request is
//! [`crate::keys_page`].

use std::collections::BTreeMap;

use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_core::membership::{self, Resolved};

use crate::Relay;
use crate::error::ErrorCode;
use crate::relay::RETRIES;
use crate::store::{PersonKeyPut, PersonKeyRecord, PutOutcome, RelayStore};

impl<S: RelayStore> Relay<S> {
    /// `person-keys`: the person-key records of `space`, except those of a
    /// key an accepted shred erases and no accepted take-back restored.
    /// Once a person's key is shredded, nobody may recognize that person
    /// again (Carsten, 2026-12-13, NOC-962): the relay keeps the record of
    /// a provisional shred, but serves it to no member until a take-back.
    pub async fn person_keys(
        &self,
        reader: MemberId,
        space: SpaceId,
    ) -> Result<Vec<PersonKeyRecord>, ErrorCode> {
        self.check_reader(reader, space).await?;
        let records = self.store().person_keys(space).await?;
        let known = self.known(space).await?;
        let served = records
            .into_iter()
            .filter(|record| {
                known
                    .resolved
                    .person_key(record.id.0)
                    .is_none_or(|key| !key.erased())
            })
            .collect();
        self.keep(space, known);
        Ok(served)
    }

    /// `put-person-keys`: stores the records, each replacing the record of
    /// its person-key id, when `uploader` is a current member and every
    /// record is acceptable; otherwise `bad_record`, and nothing is stored.
    /// A record is acceptable when its writer's signature verifies, an
    /// accepted person-key entry of its id announces its generation and
    /// record hash, no accepted shred destroyed its id, and its generation
    /// is the generation of the record it replaces, or descends from it.
    /// The records of one request are checked in order, each against the
    /// one before it of the same id.
    ///
    /// The backend stores the records only if every record it replaces is
    /// still the one they were checked against. When another put got there
    /// first, the core checks them again against the log and the records
    /// as they are now, as it retries an overtaken append.
    pub async fn put_person_keys(
        &self,
        uploader: MemberId,
        space: SpaceId,
        records: Vec<PersonKeyRecord>,
    ) -> Result<(), ErrorCode> {
        self.check_reader(uploader, space).await?;
        for _ in 0..RETRIES {
            let puts = self.checked_puts(space, &records).await?;
            match self.store().put_person_keys(space, puts).await? {
                PutOutcome::Stored => return Ok(()),
                PutOutcome::Moved { .. } => continue,
            }
        }
        Err(ErrorCode::Unavailable)
    }

    /// The records as puts on the stored records they replace, or
    /// `bad_record` when one is not acceptable.
    async fn checked_puts(
        &self,
        space: SpaceId,
        records: &[PersonKeyRecord],
    ) -> Result<Vec<PersonKeyPut>, ErrorCode> {
        let known = self.known(space).await?;
        let puts = self.puts(space, &known.resolved, records).await;
        self.keep(space, known);
        puts
    }

    /// The records as puts on the stored records they replace, judged by
    /// the space's control state `resolved`. It reads the stored records
    /// of the records' ids alone (NOC-435).
    async fn puts(
        &self,
        space: SpaceId,
        resolved: &Resolved,
        records: &[PersonKeyRecord],
    ) -> Result<Vec<PersonKeyPut>, ErrorCode> {
        let ids = records.iter().map(|record| record.id).collect();
        let mut current: BTreeMap<[u8; 16], u64> = self
            .store()
            .person_keys_of(space, ids)
            .await?
            .into_iter()
            .map(|r| (r.id.0, r.generation))
            .collect();
        let mut puts = Vec::with_capacity(records.len());
        for record in records {
            let replaces = current.insert(record.id.0, record.generation);
            if !acceptable(resolved, space, record, replaces) {
                return Err(ErrorCode::BadRecord);
            }
            puts.push(PersonKeyPut {
                record: record.clone(),
                replaces,
            });
        }
        Ok(puts)
    }

    /// The space exists and `reader` is a current member of it.
    async fn check_reader(&self, reader: MemberId, space: SpaceId) -> Result<(), ErrorCode> {
        if self.store().head(space).await?.is_none() {
            return Err(ErrorCode::UnknownSpace);
        }
        self.check_uploader(reader, space).await
    }
}

/// RFC 0007's four conditions on a record, past the uploader's.
fn acceptable(
    resolved: &Resolved,
    space: SpaceId,
    record: &PersonKeyRecord,
    replaces: Option<u64>,
) -> bool {
    let id = record.id.0;
    let signed = resolved.member(record.writer).is_some_and(|writer| {
        membership::verify_record(
            &writer.key,
            space,
            id,
            record.generation,
            &record.wrapped,
            &record.signature,
        )
    });
    let hash = membership::record_hash(&record.wrapped);
    let announced = resolved
        .person_key(id)
        .is_some_and(|key| !key.destroyed() && key.records.contains(&(record.generation, hash)));
    let descends = replaces.is_none_or(|stored| resolved.descends(record.generation, stored));
    signed && announced && descends
}
