//! How far a push of a space goes once its stored files had their turn
//! (RFC 0022, "Writing"; NOC-1097), apart from the uploads themselves.

use std::collections::BTreeSet;

use ncdb_core::ids::SpaceId;
use ncdb_core::sealed_file::FileId;

use super::super::super::push_order;
use super::super::super::transport::Transport;
use super::super::{End, Session, with};
use super::Files;

impl<T: Transport> Session<'_, T> {
    /// The stored files a push of `space` sends before its changes (RFC
    /// 0022, "Writing"): whether the relay does not hold the space yet, and
    /// the local position of the last change the push may carry, after
    /// `after` and at most `through`; while a file fails on the way or
    /// waits for its wave, the one before the first change that names a
    /// file not up yet (`push_order`). `None` when nothing of the space goes up this time.
    pub(in super::super) async fn files_before_push(
        &mut self,
        space: SpaceId,
        after: u64,
        through: u64,
    ) -> Result<Option<(bool, u64)>, End> {
        Ok(match self.upload_files(space).await? {
            Files::Ready => Some((false, through)),
            Files::NoSpace => Some((true, through)),
            Files::Later => None,
            Files::Blocked | Files::Wave => {
                let skipped: BTreeSet<FileId> = (self.files.given_up.iter())
                    .chain(self.files.refused.keys())
                    .filter(|(at, _)| *at == space)
                    .map(|(_, id)| *id)
                    .collect();
                let waiting: BTreeSet<FileId> =
                    with(self.db, |inner| crate::stored_file::waiting(inner, space))?
                        .map_err(|error| self.ended("files", error))?
                        .into_iter()
                        .filter(|id| !skipped.contains(id))
                        .collect();
                // One page at a time, each under the lock of its own.
                let mut at = after;
                let last = loop {
                    if waiting.is_empty() {
                        break through;
                    }
                    let scan = with(self.db, |inner| {
                        push_order::scan_page(inner, space, at, through, &waiting)
                    })?
                    .map_err(|error| self.ended("files", error))?;
                    match scan {
                        push_order::Scan::Stop(position) => {
                            break position.saturating_sub(1).max(after);
                        }
                        push_order::Scan::Next(next) => at = next,
                        push_order::Scan::Through => break through,
                    }
                };
                Some((false, last))
            }
        })
    }
}
