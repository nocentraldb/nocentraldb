//! Joining a space (RFC 0006, "A space being joined"; RFC 0007, "Keys and
//! the person-key store"): before its first pull of a space whose genesis
//! it cannot open yet, the member reads the space's control changes
//! through `keys`, page after page, and folds each page in one go, so that
//! the pull's sealed changes open as their pages arrive instead of waiting
//! as "no key" until the pull reaches the member's envelope at the head of
//! the log. Every entry goes through the same checks as from a pull, and
//! the cursor stays where it is.
//!
//! **What this does not do.** It is a shortcut, never a source the space
//! depends on: an answer without key 6, an older relay's
//! error, a download that fails or a relay that stops naming a later
//! position all end it, and the pull then brings every control change
//! again in position order, as it did before.

use ncdb_core::ids::SpaceId;

use super::super::transport::Transport;
use super::super::{apply, large, wire};
use super::{End, Session, with};
use wire::Answer;

impl<T: Transport> Session<'_, T> {
    /// Reads the control changes of `space` through `keys` when the member
    /// joins it.
    pub(super) async fn join(&mut self, space: SpaceId) -> Result<(), End> {
        if !with(self.db, |inner| apply::joining(inner, space))? {
            return Ok(());
        }
        let mut after = 0;
        loop {
            let req = self.req();
            self.send(wire::keys(req, space, self.epoch, after)).await?;
            let Answer::Keys {
                entries,
                controls,
                next,
                ..
            } = self.ask(req).await?
            else {
                // An older relay's `malformed`, a space the relay does not
                // hold, a member it refuses: the pull answers the same.
                return Ok(());
            };
            let (entries, missed) = large::fetch(entries).await;
            let complete = missed.is_none();
            with(self.db, |inner| apply::controls(inner, space, entries))?
                .map_err(|error| self.ended("keys", error))?;
            match next {
                Some(next) if controls && complete && next > after => after = next,
                _ => return Ok(()),
            }
        }
    }
}
