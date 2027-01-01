//! A stored file copied into another space's store, after the relay
//! copied it there for a move (RFC 0022, "Moving and copying an object";
//! NOC-954).

use super::running::AddGuard;
use super::{FileStore, Local, Row, Storage, StoreError, keys, layout, name_after_row};
use crate::ids::SpaceId;
use crate::sealed_file::FileId;
use crate::view::View;

/// The name a copy into a space writes under until the copy is whole,
/// kept out of the tidying while it lives. A caller whose storage must
/// make a name before it writes there, as a browser's does, takes it
/// from [`FileStore::copy_name`] before the copy (NOC-853).
pub struct CopyName {
    to: SpaceId,
    name: String,
    _guard: AddGuard,
}

impl CopyName {
    /// The name in the store.
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl<S: Storage> FileStore<S> {
    /// A name for a copy into the store of `to`, drawn as an add's.
    ///
    /// # Panics
    ///
    /// When the platform has no secure random generator.
    pub fn copy_name(&self, to: SpaceId) -> CopyName {
        let name = layout::adding(to, *keys::random::<16>());
        CopyName {
            to,
            _guard: AddGuard::new(&self.running, &name),
            name,
        }
    }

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
        let name = self.copy_name(to);
        self.copy_as(view, from, id, &name)
    }

    /// [`FileStore::copy`] under `name`, which [`FileStore::copy_name`]
    /// gave for the space the file goes to.
    pub fn copy_as(
        &mut self,
        view: &mut View,
        from: SpaceId,
        id: FileId,
        name: &CopyName,
    ) -> Result<(), StoreError> {
        let to = name.to;
        if self.local(to, id)? == Local::Here {
            return Ok(());
        }
        if self.local(from, id)? != Local::Here {
            return Err(StoreError::NotLocal);
        }
        let source = layout::file(from, id);
        let size = self.storage.size(&source)?.ok_or(StoreError::NotLocal)?;
        if let Err(error) = self.storage.copy(&source, &name.name) {
            // A name left behind is swept when the store opens; the copy's
            // own error is what the caller hears.
            let _ = self.storage.remove(&name.name);
            return Err(error.into());
        }
        name_after_row(self, view, to, id, size, Row::Downloaded, &name.name)
    }
}
