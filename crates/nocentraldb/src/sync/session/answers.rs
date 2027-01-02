//! What the relay sends besides the answer a request waits for: errors
//! about a space, the entries of a subscription, and the messages it sends
//! on its own.

use std::time::Duration;

use ncdb_core::ids::SpaceId;

use super::super::transport::Transport;
use super::super::wire::{self, Answer};
use super::super::{apply, large};
use super::{End, Session, with};

impl<T: Transport> Session<'_, T> {
    /// Handles an answer about `space` that is not the one asked for: an
    /// error, or entries of a subscription.
    pub(super) fn answer(&mut self, space: SpaceId, answer: Answer) -> Result<(), End> {
        match answer {
            Answer::Entries { entries, head, .. } => {
                // An entry that comes as a download link waits for a pull,
                // which fetches it: the space has a gap from there.
                let (entries, complete) = large::inline(entries);
                self.entries(space, entries)?;
                let cursor = with(self.db, |inner| {
                    apply::heard(inner, space, head);
                    apply::cursor(inner, space)
                })?;
                if cursor < head || !complete {
                    self.gaps.insert(space);
                } else {
                    with(self.db, |inner| apply::caught_up(inner, space))?;
                }
                Ok(())
            }
            Answer::Error {
                code,
                retry_after,
                removal,
                ..
            } => match code.as_str() {
                "not_member" | "removed_member" => {
                    // The member folds its own removal, as every member
                    // does, before it stops syncing the space (RFC 0008, "A
                    // member removed while offline who keeps writing").
                    // Both happen under one lock, so no reader sees the
                    // space without a role while the sync status does not
                    // yet report the code (NOC-402).
                    with(self.db, |inner| {
                        if let Some(removal) = removal {
                            apply::removal(inner, space, removal)?;
                        }
                        apply::stop(inner, space, code);
                        Ok::<(), ncdb_core::view::Error>(())
                    })?
                    .map_err(|error| self.ended("removal", error))
                }
                // No subscription while the relay does not hold the space.
                "unknown_space" => Ok(()),
                // The cursor points before a range the relay moved into
                // the archive, which this SDK cannot fetch: only this space
                // stops, and the session goes on with the others (NOC-630).
                apply::COMPACTED => {
                    self.subscribed.remove(&space);
                    self.subscriptions
                        .retain(|_, subscribed| *subscribed != space);
                    self.gaps.remove(&space);
                    with(self.db, |inner| apply::compacted(inner, space))
                }
                _ => {
                    let why = match retry_after {
                        Some(seconds) => format!("{code}, retry after {seconds} s"),
                        None => code.clone(),
                    };
                    self.ended("answer", why);
                    Err(End::Lost {
                        progress: false,
                        retry_after: retry_after.map(Duration::from_secs),
                    })
                }
            },
            _ => Ok(()),
        }
    }

    /// A message the relay sent on its own: live entries, the end of a
    /// subscription, or `added`. Entries of a space this session did not
    /// subscribe to are ignored: a relay sends them only by mistake, and
    /// folding them would make that space one the database syncs. A space
    /// the member was added to is synced by [`Session::serve`] next, as a
    /// space named in `welcome` is, before it waits again.
    pub(super) fn live(&mut self, answer: Answer) -> Result<(), End> {
        let Some(answer) = self.mailbox_answer(answer)? else {
            return Ok(());
        };
        if let Answer::Added { space } = answer {
            if with(self.db, |inner| apply::added(inner, space))?
                .map_err(|error| self.ended("added", error))?
            {
                self.subscribed.remove(&space);
                self.added = true;
            }
            return Ok(());
        }
        let space = match &answer {
            Answer::Entries { space, .. } => {
                Some(*space).filter(|space| self.subscribed.contains(space))
            }
            other => other
                .req()
                .and_then(|req| self.subscriptions.get(&req).copied()),
        };
        match space {
            Some(space) => self.answer(space, answer),
            None => Ok(()),
        }
    }

    pub(super) fn entries(&mut self, space: SpaceId, entries: Vec<wire::Entry>) -> Result<(), End> {
        // New changes may name files the relay did not hold: they are asked
        // for again.
        let gap = with(self.db, |inner| {
            inner.loads.asked_again(space);
            apply::entries(inner, space, entries)
        })?
        .map_err(|error| self.ended("entries", error))?;
        if gap {
            self.gaps.insert(space);
        }
        Ok(())
    }
}
