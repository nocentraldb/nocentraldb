//! The frame of every call that touches the member's store (pm,
//! 2026-12-29, NOC-853). Natively it does nothing. In a browser the store
//! lies on OPFS, where opening, renaming and removing a file are
//! asynchronous: [`prepare`] opens the handles of the names the call
//! touches before it, and [`Prepared::settle`] does the renames and
//! removes it recorded before it answers. The first call of an opening also
//! begins the store's tidying, in the background, after it.

use ncdb_core::file_store::layout;
use ncdb_core::ids::SpaceId;
use ncdb_core::sealed_file::FileId;

use std::sync::{Arc, Mutex};

use crate::db::Inner;
use crate::error::Error;

/// The names of the stored file `id` of `space`: its own, and its
/// download's.
pub(crate) fn names_of(space: SpaceId, id: FileId) -> Vec<String> {
    vec![layout::file(space, id), layout::part(space, id)]
}

/// A call's preparation; natively nothing.
pub(crate) struct Prepared {
    #[cfg(target_arch = "wasm32")]
    held: Option<(super::opfs::Opfs, super::opfs::Lease)>,
}

impl Prepared {
    /// Lets the call's handles go without settling, for a call that
    /// changed nothing in the store.
    pub(crate) fn release(self) {}
}

/// Prepares the store of the database `inner` for a call that touches
/// `names`.
pub(crate) async fn prepare(
    inner: &Arc<Mutex<Inner>>,
    names: Vec<String>,
) -> Result<Prepared, Error> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (inner, names);
        Ok(Prepared {})
    }
    #[cfg(target_arch = "wasm32")]
    {
        let opfs = crate::lock::lock(inner)
            .files
            .as_ref()
            .and_then(|store| store.storage().on_opfs().cloned());
        let Some(opfs) = opfs else {
            return Ok(Prepared { held: None });
        };
        let lease = opfs.prepare(&names).await.map_err(io_failed)?;
        if opfs.begin_tidying() {
            tidy::later(Arc::downgrade(inner), opfs.clone());
        }
        Ok(Prepared {
            held: Some((opfs, lease)),
        })
    }
}

impl Prepared {
    /// Does what the call recorded on OPFS, before it answers; natively
    /// nothing.
    pub(crate) async fn settle(&self) -> Result<(), Error> {
        #[cfg(target_arch = "wasm32")]
        if let Some((opfs, lease)) = &self.held {
            opfs.settle(lease).await.map_err(io_failed)?;
        }
        Ok(())
    }

    /// Makes `name`, which the call prepared, as an empty file on OPFS, so
    /// that the writes that follow go through its handle; natively
    /// nothing, since a write creates it.
    pub(crate) async fn create(&self, name: &str) -> Result<(), Error> {
        #[cfg(target_arch = "wasm32")]
        if let Some((opfs, _)) = &self.held {
            opfs.create(name).await.map_err(io_failed)?;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = name;
        Ok(())
    }

    /// Also holds the handles of `names` for as long as this lives, as an
    /// add's file once it has a name.
    pub(crate) async fn also(&mut self, names: Vec<String>) -> Result<(), Error> {
        #[cfg(target_arch = "wasm32")]
        if let Some((opfs, lease)) = &mut self.held {
            let more = opfs.prepare(&names).await.map_err(io_failed)?;
            lease.join(more);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = names;
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
fn io_failed(error: std::io::Error) -> Error {
    super::store_error(ncdb_core::file_store::StoreError::Io(error))
}

/// The store's tidying in a browser, once per opening, after its first
/// file call (RFC 0022, "When work stops"; pm, 2026-12-29, NOC-853).
#[cfg(target_arch = "wasm32")]
mod tidy {
    use std::sync::{Mutex, Weak};

    use super::super::opfs::Opfs;
    use crate::db::Inner;

    /// How long a browser keeps a file that no write set (RFC 0022,
    /// "Writing"; NOC-1075): another tab, or the page itself after a
    /// takeover, may still set it meanwhile.
    const UNSET_KEPT: u64 = 24 * 60 * 60 * 1000;

    /// Whether an unset file added at `added_at` is to go at `now`: 24
    /// hours after it was added, at once when its version kept no time,
    /// and also when the device's clock went back more than 24 hours, so
    /// that nothing stays for ever.
    fn expired(added_at: Option<u64>, now: u64) -> bool {
        match added_at {
            None => true,
            Some(at) => now.abs_diff(at) > UNSET_KEPT,
        }
    }

    /// Lists the folder, prepares every name the tidying may touch, and
    /// tidies, beside the calls that run meanwhile; it stops when the
    /// database is given up. It also deletes the files no write set for 24
    /// hours.
    pub(super) fn later(db: Weak<Mutex<Inner>>, opfs: Opfs) {
        wasm_bindgen_futures::spawn_local(async move {
            let Ok(listed) = opfs.list().await else {
                return;
            };
            let mut names = listed.clone();
            {
                let Some(shared) = db.upgrade() else { return };
                let inner = crate::lock::lock(&shared);
                let Ok(rows) = inner.view.stored_file_records() else {
                    return;
                };
                for (space, id, _) in rows {
                    names.extend(super::names_of(space, id));
                }
            }
            names.sort();
            names.dedup();
            let Ok(lease) = opfs.prepare(&names).await else {
                return;
            };
            {
                let Some(shared) = db.upgrade() else { return };
                let mut inner = crate::lock::lock(&shared);
                let Inner { files, view, .. } = &mut *inner;
                let Some(store) = files.as_mut() else { return };
                let _ = store.tidy(view, &listed);
                if let Ok(unset) = view.unset_stored_files_added() {
                    let now = crate::clock::now_millis();
                    for (space, id, added_at) in unset {
                        // Not one a session holds between its row and its
                        // name, whose time it is just writing.
                        if expired(added_at, now) && !store.is_held(space, id) {
                            let _ = store.remove(view, space, id);
                        }
                    }
                }
            }
            if db.upgrade().is_none() {
                return;
            }
            let _ = opfs.settle(&lease).await;
        });
    }
}
