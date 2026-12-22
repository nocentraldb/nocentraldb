//! The end of a restore (RFC 0007, "Restores and the relay epoch";
//! NOC-890). A restore brings the relay's tables back as they were at a
//! point in time. Before the relay serves a request again, it re-applies
//! the effects of every accepted shred entry in the restored log, so no
//! person-key record survives that such a shred deleted, and then draws a
//! new relay epoch.
//!
//! Only a stored record can survive a shred, so a run reads only the
//! spaces that hold records ([`RelayStore::person_key_spaces`]), resolves
//! each one's control changes and deletes the records of the keys its
//! state names as destroyed, as accepting the shred did. A provisional
//! shred keeps its record until an accepted finalize, here too. Deleting
//! again what is gone changes nothing, so a run can stop after any space
//! and the next one continue after it, or start over. The epoch comes
//! last, once every space is checked, so it says the restore is done.
//!
//! The relay does not refuse requests by itself while a restore is not
//! ended: the operator keeps it closed until a run reports
//! [`EndRestore::Done`] (`docs/relay-deploy.md`, "Restore the relay").

use ncdb_core::ids::SpaceId;

use crate::Relay;
use crate::error::ErrorCode;
use crate::shred::destroyed;
use crate::store::{Epoch, RelayStore};

/// How many spaces a run reads from the store at once.
const SPACES_PER_READ: u32 = 100;

/// How far a run of [`Relay::end_restore`] got.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndRestore {
    /// The run stopped after `after`, and drew no epoch: the next run
    /// continues after it. `spaces` it checked and `deleted` records it
    /// deleted.
    Paused {
        after: SpaceId,
        spaces: u64,
        deleted: u64,
    },
    /// Every space is checked and `epoch` is the relay's new epoch, so the
    /// relay may serve requests again. `spaces` this run checked and
    /// `deleted` records it deleted.
    Done {
        epoch: Epoch,
        spaces: u64,
        deleted: u64,
    },
}

impl<S: RelayStore> Relay<S> {
    /// Ends a restore: re-applies the accepted shreds of every space after
    /// `after` that holds person-key records, then draws a new epoch. After
    /// each space it asks `more` whether to go on; when it says no and
    /// spaces are left, the run stops and names the space it checked last.
    /// Run it while the relay serves no request.
    pub async fn end_restore(
        &self,
        after: Option<SpaceId>,
        mut more: impl FnMut() -> bool,
    ) -> Result<EndRestore, ErrorCode> {
        let (mut after, mut spaces, mut deleted) = (after, 0, 0);
        loop {
            let page = self
                .store()
                .person_key_spaces(after, SPACES_PER_READ)
                .await?;
            let Some(&last) = page.last() else {
                break;
            };
            let full = page.len() == SPACES_PER_READ as usize;
            for space in page {
                deleted += self.reapply_shreds(space).await?;
                spaces += 1;
                after = Some(space);
                let left = space != last || full;
                if left && !more() {
                    return Ok(EndRestore::Paused {
                        after: space,
                        spaces,
                        deleted,
                    });
                }
            }
        }
        let epoch = self.store().new_epoch().await?;
        Ok(EndRestore::Done {
            epoch,
            spaces,
            deleted,
        })
    }

    /// Deletes the stored records of the keys the space's control changes
    /// name as destroyed, and returns how many it deleted.
    async fn reapply_shreds(&self, space: SpaceId) -> Result<u64, ErrorCode> {
        // The space's memory, if any, holds nothing the log does not, so
        // it is used and then dropped, never kept across the new epoch.
        let known = self.known(space).await?;
        let shredded = destroyed(&known.resolved);
        if shredded.is_empty() {
            return Ok(0);
        }
        let ids: Vec<_> = self
            .store()
            .person_keys(space)
            .await?
            .into_iter()
            .map(|record| record.id)
            .filter(|id| shredded.contains(&id.0))
            .collect();
        if ids.is_empty() {
            return Ok(0);
        }
        let count = ids.len() as u64;
        self.store().delete_person_keys(space, ids).await?;
        Ok(count)
    }
}
