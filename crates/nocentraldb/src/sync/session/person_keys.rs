//! The person-key records of a space on the way up and down (RFC 0007,
//! `put-person-keys` and `person-keys`), each request and each answer
//! one message of at most `MAX_MESSAGE` bytes ("Pages of person-key
//! records"; NOC-1025).

use ncdb_core::ids::SpaceId;

use super::super::person_keys;
use super::super::transport::Transport;
use super::super::wire::{self, Answer};
use super::{End, Session, ended, with};

impl<T: Transport> Session<'_, T> {
    /// Puts the person-key records of `space` this member wrote, once the
    /// relay confirmed the changes that announce them (RFC 0007,
    /// `put-person-keys`; `person_keys::ready`); the others wait for a
    /// later push. They go in requests that each fit into one message
    /// ([`batches`]), one after the other, and each request's records are
    /// done once the relay answers it. A record the relay refuses with
    /// `bad_record` is dropped, the whole request with it, since the relay
    /// stores none of them; any other answer, or a connection that ends
    /// first, keeps the records of that request and of the requests after
    /// it for the next connection.
    pub(super) async fn put_person_keys(&mut self, space: SpaceId) -> Result<(), End> {
        let records = with(self.db, |inner| {
            let waiting = inner
                .sync
                .as_mut()
                .and_then(|sync| sync.puts.remove(&space))
                .unwrap_or_default();
            let (send, keep) = person_keys::ready(inner, space, waiting);
            if let Some(sync) = inner.sync.as_mut()
                && !keep.is_empty()
            {
                sync.puts.entry(space).or_default().extend(keep);
            }
            // Only the newest record of each person key goes, as `again`
            // chooses them: an older one in the same request as a newer
            // one would make the relay refuse both. The older one waits
            // no longer.
            let (send, older) = newest(inner, space, send);
            person_keys::put_done(&mut inner.view, space, &older).map(|()| send)
        })?
        .map_err(|error| self.ended("put-person-keys", error))?;
        if records.is_empty() {
            return Ok(());
        }
        let keep = |records: Vec<wire::Record>| {
            with(self.db, |inner| {
                if let Some(sync) = inner.sync.as_mut() {
                    sync.puts.entry(space).or_default().extend(records);
                }
            })
        };
        // Taken, or refused for good: the kept records wait no longer.
        let done = |records: &[wire::Record]| {
            with(self.db, |inner| {
                person_keys::put_done(&mut inner.view, space, records)
            })?
            .map_err(|error| ended(self.db, "put-person-keys", error))
        };
        let mut batches = batches(space, records).into_iter();
        while let Some(batch) = batches.next() {
            let req = self.req();
            let answer = match self.send(wire::put_person_keys(req, space, &batch)).await {
                Ok(()) => self.ask(req).await,
                Err(end) => Err(end),
            };
            let mut rest = || {
                batch
                    .iter()
                    .cloned()
                    .chain(batches.by_ref().flatten())
                    .collect()
            };
            match answer {
                Ok(Answer::Other { .. }) => {
                    if let Err(end) = done(&batch) {
                        let _ = keep(batches.by_ref().flatten().collect());
                        return Err(end);
                    }
                }
                Ok(Answer::Error { code, .. }) if code == "bad_record" => {
                    if let Err(end) = done(&batch) {
                        let _ = keep(batches.by_ref().flatten().collect());
                        return Err(end);
                    }
                }
                Ok(answer) => {
                    keep(rest())?;
                    return self.answer(space, answer);
                }
                Err(end) => {
                    // Kept for the next connection; `with` fails only once
                    // the database is gone, when nothing is left to keep
                    // them for.
                    let _ = keep(rest());
                    return Err(end);
                }
            }
        }
        Ok(())
    }

    /// Fetches the person-key records of `space`, every page of them, when
    /// its log names a person key, holds each person key whose record
    /// holds (`person_keys::accept`), and keeps the accounts of the writers
    /// whose signed records failed, which the space status names. Each
    /// page is held as it arrives; an older relay answers with every
    /// record and no `next`, or with `too_large` for a space whose records
    /// do not fit into one message.
    pub(super) async fn fetch_person_keys(&mut self, space: SpaceId) -> Result<(), End> {
        let named = with(self.db, |inner| {
            inner
                .spaces
                .get(&space)
                .is_some_and(|state| state.checks.resolved().person_keys().next().is_some())
        })?;
        if named {
            let mut bad = std::collections::BTreeSet::new();
            let mut after = None;
            loop {
                let req = self.req();
                self.send(wire::person_keys(req, space, after)).await?;
                let (records, next) = match self.ask(req).await? {
                    Answer::PersonKeys { records, next, .. } => (records, next),
                    Answer::Error { code, .. } if code == "too_large" => {
                        // A relay before pages, for a space whose records
                        // do not fit into one message: the status names
                        // the code, the keys wait for a later fetch, and
                        // the session goes on with the other spaces.
                        return with(self.db, |inner| {
                            if let Some(sync) = inner.sync.as_mut() {
                                sync.error = Some(wire::mapped_code(&code));
                            }
                        });
                    }
                    answer => return self.answer(space, answer),
                };
                with(self.db, |inner| {
                    let crate::db::Inner { view, spaces, .. } = inner;
                    if let Some(state) = spaces.get_mut(&space) {
                        for record in &records {
                            let outcome = person_keys::fetched(view, state, space, record)?;
                            if let person_keys::Outcome::Bad(account) = outcome {
                                bad.insert(account);
                            }
                        }
                    }
                    Ok(())
                })?
                .map_err(|error: ncdb_core::view::Error| self.ended("person-keys", error))?;
                // A `next` that does not move past the cursor and the
                // records served would keep this loop asking forever.
                if let Some(next) = next
                    && !(after.is_none_or(|after| next > after)
                        && records.last().is_none_or(|last| next >= last.person_key))
                {
                    return Err(self.ended(
                        "person-keys",
                        "the page's next did not move past the records served",
                    ));
                }
                match next {
                    Some(next) => after = Some(next),
                    None => break,
                }
            }
            with(self.db, |inner| {
                if let Some(state) = inner.spaces.get_mut(&space) {
                    state.bad_person_key_records = bad;
                }
            })?;
        }
        with(self.db, |inner| {
            let crate::db::Inner { view, spaces, .. } = inner;
            let Some(state) = spaces.get_mut(&space) else {
                return Ok(());
            };
            state.person_keys_fetched = true;
            // The fetched keys open the space's personal fields.
            crate::personal::refresh(view, space, state)
        })?
        .map_err(|error| self.ended("person-keys", error))
    }
}

/// The most records one `put-person-keys` request carries: the items one
/// DynamoDB transaction holds. A relay on AWS writes a request's records
/// in one `TransactWriteItems` (`TRANSACTION_ITEMS` in `ncdb-relay-aws`,
/// `keys::put_person_keys`) and answers a larger request `unavailable`
/// (NOC-1060).
const TRANSACTION_ITEMS: usize = 100;

/// `records` in requests of `put-person-keys` that each fit into one
/// message and hold at most [`TRANSACTION_ITEMS`] records, in their order:
/// a record is as large in every request, so each one's size is measured
/// once. A record too large for a request of its own goes alone, and the
/// relay refuses it as any message too large.
fn batches(space: SpaceId, records: Vec<wire::Record>) -> Vec<Vec<wire::Record>> {
    let empty = wire::put_person_keys(u64::MAX, space, &[]).len();
    // The array's length grows by up to 8 bytes as it fills.
    let overhead = empty + 8;
    let mut batches: Vec<Vec<wire::Record>> = Vec::new();
    let mut size = overhead;
    for record in records {
        let grows =
            wire::put_person_keys(u64::MAX, space, std::slice::from_ref(&record)).len() - empty;
        match batches.last_mut() {
            Some(batch) if batch.len() < TRANSACTION_ITEMS && size + grows <= wire::MAX_MESSAGE => {
                batch.push(record);
                size += grows;
            }
            _ => {
                batches.push(vec![record]);
                size = overhead + grows;
            }
        }
    }
    batches
}

/// `records` split into the newest of each person key, which go to the
/// relay, and the others: a record is older when another of its key has a
/// generation that descends from its own, as `person_keys::again` judges.
fn newest(
    inner: &crate::db::Inner,
    space: SpaceId,
    records: Vec<wire::Record>,
) -> (Vec<wire::Record>, Vec<wire::Record>) {
    let Some(state) = inner.spaces.get(&space) else {
        return (records, Vec::new());
    };
    let resolved = state.checks.resolved();
    let older = |record: &wire::Record| {
        records.iter().any(|other| {
            other.person_key == record.person_key
                && other.generation != record.generation
                && resolved.descends(other.generation, record.generation)
        })
    };
    let (older, newest): (Vec<_>, Vec<_>) = records.iter().cloned().partition(older);
    (newest, older)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small record: a wrapped key of 8 bytes and a signature.
    fn record(n: u16) -> wire::Record {
        let mut person_key = [0; 16];
        person_key[..2].copy_from_slice(&n.to_be_bytes());
        wire::Record {
            person_key,
            generation: 1,
            writer: [7; 32],
            wrapped: vec![9; 8],
            signature: [5; 64],
        }
    }

    /// A relay on AWS writes the records of one request in one DynamoDB
    /// transaction, which holds at most 100 items, and answers a larger
    /// request `unavailable` (NOC-1060). 130 small records fit into one
    /// message, but not into one transaction.
    #[test]
    fn a_request_holds_at_most_100_records_and_fits_one_message() {
        let space = SpaceId([3; 16]);
        let records: Vec<wire::Record> = (0..130).map(record).collect();
        let sent = batches(space, records.clone());
        let sizes: Vec<usize> = sent.iter().map(Vec::len).collect();
        assert_eq!(sizes, [100, 30]);
        assert!(
            sent.iter()
                .all(|batch| wire::put_person_keys(u64::MAX, space, batch).len()
                    <= wire::MAX_MESSAGE)
        );
        assert_eq!(sent.concat(), records, "every record, once, in order");
    }
}
