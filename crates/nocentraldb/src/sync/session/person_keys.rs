//! The person-key records of a space on the way up and down (RFC 0007,
//! `put-person-keys` and `person-keys`).

use ncdb_core::ids::SpaceId;

use super::super::person_keys;
use super::super::transport::Transport;
use super::super::wire::{self, Answer};
use super::{End, Session, lost, with};

impl<T: Transport> Session<'_, T> {
    /// Puts the person-key records of `space` this member wrote, once the
    /// relay confirmed the changes that announce them (RFC 0007,
    /// `put-person-keys`; `person_keys::ready`); the others wait for a
    /// later push. A record the relay refuses with `bad_record` is
    /// dropped, the whole request with it, since the relay stores none of
    /// them; any other answer, or a connection that ends first, keeps them
    /// for the next connection.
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
            send
        })?;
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
        let req = self.req();
        let answer = match self.send(wire::put_person_keys(req, space, &records)).await {
            Ok(()) => self.ask(req).await,
            Err(end) => Err(end),
        };
        // Taken, or refused for good: the kept records wait no longer.
        let done = |records: &[wire::Record]| {
            with(self.db, |inner| {
                person_keys::put_done(&mut inner.view, space, records)
            })?
            .map_err(|_| lost())
        };
        match answer {
            Ok(Answer::Other { .. }) => done(&records),
            Ok(Answer::Error { code, .. }) if code == "bad_record" => done(&records),
            Ok(answer) => {
                keep(records)?;
                self.answer(space, answer)
            }
            Err(end) => {
                // Kept for the next connection; `with` fails only once the
                // database is gone, when nothing is left to keep them for.
                let _ = keep(records);
                Err(end)
            }
        }
    }

    /// Fetches the person-key records of `space`, when its log names a
    /// person key, holds each person key whose record holds
    /// (`person_keys::accept`), and keeps the accounts of the writers whose
    /// signed records failed, which the space status names.
    pub(super) async fn fetch_person_keys(&mut self, space: SpaceId) -> Result<(), End> {
        let named = with(self.db, |inner| {
            inner
                .spaces
                .get(&space)
                .is_some_and(|state| state.checks.resolved().person_keys().next().is_some())
        })?;
        if named {
            let req = self.req();
            self.send(wire::person_keys(req, space, None)).await?;
            match self.ask(req).await? {
                Answer::PersonKeys { records, .. } => {
                    with(self.db, |inner| {
                        let crate::db::Inner { view, spaces, .. } = inner;
                        if let Some(state) = spaces.get_mut(&space) {
                            let mut bad = std::collections::BTreeSet::new();
                            for record in &records {
                                let outcome = person_keys::fetched(view, state, space, record)?;
                                if let person_keys::Outcome::Bad(account) = outcome {
                                    bad.insert(account);
                                }
                            }
                            state.bad_person_key_records = bad;
                        }
                        Ok(())
                    })?
                    .map_err(|_: ncdb_core::view::Error| lost())?;
                }
                answer => return self.answer(space, answer),
            }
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
        .map_err(|_| lost())
    }
}
