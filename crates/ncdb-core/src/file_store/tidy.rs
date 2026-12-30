//! The store's tidying (RFC 0022, "On a member"; pm, 2026-12-29, NOC-853).
//! A crash or a killed app can leave three things behind: a file being
//! added, which no write can name; a file under its own name without a
//! row, from a release killed after its row went and before its file did,
//! which loses nothing, since a row is written before a file takes its
//! name, so such a file was being let go; and a row whose file is not
//! there whole, from an add or a download killed between its row and its
//! rename. Natively a store tidies as it opens. A browser builds its store
//! without tidying, so that opening costs no listing, and tidies later,
//! beside running work, from a listing taken at any time.

use std::collections::BTreeSet;

use super::{FileStore, Storage, StoreError, layout};
use crate::ids::SpaceId;
use crate::sealed_file::FileId;
use crate::view::View;

impl<S: Storage> FileStore<S> {
    /// A store over `storage` that tidies nothing: a browser opens its
    /// store so, and tidies later with [`FileStore::tidy`].
    pub fn untidied(storage: S) -> FileStore<S> {
        FileStore {
            storage,
            running: Default::default(),
        }
    }

    /// Holds the file `id` of `space` out of the tidying until the hold is
    /// dropped: from the add or download that wrote its row until its
    /// rename is done.
    pub fn hold(&self, space: SpaceId, id: FileId) -> super::running::Hold {
        super::running::Hold::new(&self.running, (space, id))
    }

    /// Whether a caller holds the file `id` of `space`, or an add or a
    /// download of this store has it in work; a store that cannot tell
    /// answers that one does.
    pub fn is_held(&self, space: SpaceId, id: FileId) -> bool {
        self.running.lock().map_or(true, |running| {
            running.held.contains_key(&(space, id)) || running.files.contains_key(&(space, id))
        })
    }

    /// Tidies the store from `listed`, the names its storage held at some
    /// time before: removes each file being added and each file under its
    /// own name without a row, and forgets each row whose file is not
    /// there whole now. It never touches a file this store or one that
    /// shares its downloads is adding, downloading or holds, and a name written
    /// since the listing is not in it, so it can run beside running work.
    /// A name it cannot remove, such as one a reader holds in a browser,
    /// stays for the next tidying.
    pub fn tidy(&mut self, view: &mut View, listed: &[String]) -> Result<(), StoreError> {
        let (adding, downloading) = match self.running.lock() {
            Ok(running) => (
                running.adding.clone(),
                running
                    .files
                    .keys()
                    .chain(running.held.keys())
                    .copied()
                    .collect::<BTreeSet<_>>(),
            ),
            // A store that cannot tell what is in work touches nothing.
            Err(_) => return Ok(()),
        };
        let rows: BTreeSet<(SpaceId, FileId)> = view
            .stored_file_records()?
            .into_iter()
            .map(|(space, id, _)| (space, id))
            .collect();
        for name in listed {
            let leftover = if layout::is_adding(name) {
                !adding.contains(name)
            } else if let Some(file) = parse_file(name) {
                !rows.contains(&file) && !downloading.contains(&file)
            } else {
                false
            };
            if leftover {
                let _ = self.storage.remove(name);
            }
        }
        for (space, id, sealed_size) in view.stored_file_records()? {
            if downloading.contains(&(space, id)) {
                continue;
            }
            if self.storage.size(&layout::file(space, id))? != Some(sealed_size) {
                view.forget_stored_file(space, id)?;
            }
        }
        Ok(())
    }
}

/// The space and file id of the name of a whole stored file,
/// `<space id>/<file id>` in lowercase hex; `None` for any other name.
fn parse_file(name: &str) -> Option<(SpaceId, FileId)> {
    let (space, id) = name.split_once('/')?;
    Some((SpaceId(hex(space)?), FileId(hex(id)?)))
}

/// The bytes of `text`, exactly `N` bytes in lowercase hex.
fn hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digits = text.as_bytes();
    if digits.len() != 2 * N {
        return None;
    }
    let mut bytes = [0; N];
    let digit = |d: u8| match d {
        b'0'..=b'9' => Some(d - b'0'),
        b'a'..=b'f' => Some(d - b'a' + 10),
        _ => None,
    };
    let (pairs, _) = digits.as_chunks::<2>();
    for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
        *byte = digit(*high)? << 4 | digit(*low)?;
    }
    Some(bytes)
}
