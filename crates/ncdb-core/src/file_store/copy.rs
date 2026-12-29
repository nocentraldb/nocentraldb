//! A stored file copied into another space's store, after the relay
//! copied it there for a move (RFC 0022, "Moving and copying an object";
//! NOC-954).

use super::{FileStore, Local, Row, Storage, StoreError, keys, layout, name_after_row};
use crate::ids::SpaceId;
use crate::sealed_file::FileId;
use crate::view::View;

impl<S: Storage> FileStore<S> {
    /// Copies the stored file `id` of `from`, which the store holds
    /// whole, into the store of `to`, under a name of its own until the
    /// copy is whole, and records it committed in `view`: the relay copied
    /// it first (RFC 0022, "Moving and copying an object"; pm, 2026-12-22,
    /// NOC-954). The first stays. A file `to` holds whole already is left
    /// as it is; one `from` does not hold whole is [`StoreError::NotLocal`].
    pub fn copy(
        &mut self,
        view: &mut View,
        from: SpaceId,
        to: SpaceId,
        id: FileId,
    ) -> Result<(), StoreError> {
        if self.local(to, id)? == Local::Here {
            return Ok(());
        }
        if self.local(from, id)? != Local::Here {
            return Err(StoreError::NotLocal);
        }
        let source = layout::file(from, id);
        let size = self.storage.size(&source)?.ok_or(StoreError::NotLocal)?;
        let name = layout::adding(to, *keys::random::<16>());
        if let Err(error) = self.storage.copy(&source, &name) {
            // A name left behind is swept when the store opens; the copy's
            // own error is what the caller hears.
            let _ = self.storage.remove(&name);
            return Err(error.into());
        }
        name_after_row(self, view, to, id, size, Row::Downloaded, &name)
    }
}
