//! A rich-text field's state (RFC 0013, "Folding", "The state"): the
//! document as one Yjs update of its whole state, encoded v1 with garbage
//! collection and every map in key order, which holds pending items too; for each operation it took,
//! its author, its stamp, the runs of ids it added and the ids its delete
//! set named; the same of each rejected operation it holds as
//! placeholders (RFC 0013, "Un-folding a rejected change"); and the client
//! ids with their nonces. Its canonical CBOR is what `fs_<collection>`
//! stores.

mod codec;
#[cfg(test)]
mod reference;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod two_devices_tests;

use std::collections::BTreeMap;
use std::fmt;

use super::edit::Edit;
use super::update::{Range, Run};
use crate::clock::Hlc;
use crate::ids::{MemberId, OperationId};
use crate::redact::{Hidden, Size};

/// The state of one rich-text field. `Default` is a field nobody wrote.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct State {
    /// The document's whole state as a Yjs update, empty before the first
    /// operation.
    pub(super) document: Vec<u8>,
    /// What each operation the state took added and deleted.
    pub(super) edits: BTreeMap<OperationId, Record>,
    /// Each client id the operations added items under, with its nonce.
    pub(super) clients: BTreeMap<u64, [u8; 8]>,
    /// What each rejected operation the state holds as placeholders added
    /// and deleted.
    pub(super) placeholders: BTreeMap<OperationId, Record>,
    /// The stamp order of the latest operation that parked on the field,
    /// so that an earlier one that arrives later folds the field again in
    /// stamp order (RFC 0013, "Folding").
    pub(super) parked: Option<(Hlc, MemberId, OperationId)>,
    /// The document as Yrs holds it, once a fold loaded it: a state the
    /// view keeps between folds applies the next update to it without
    /// loading the bytes again (NOC-646). It is no part of the state's
    /// value: a clone, a comparison and the bytes leave it out.
    pub(super) loaded: Loaded,
}

/// The Yrs document of a state's `document`, when a fold loaded it. It
/// always holds what the bytes hold: [`super::document::apply`] replaces
/// both together, and drops it when Yrs refuses an update.
#[derive(Default)]
pub(super) struct Loaded(pub(super) Option<yrs::Doc>);

impl Clone for Loaded {
    /// A clone loads its document again when it folds.
    fn clone(&self) -> Loaded {
        Loaded(None)
    }
}

impl PartialEq for Loaded {
    fn eq(&self, _: &Loaded) -> bool {
        true
    }
}

impl Eq for Loaded {}

/// What the state keeps of one operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Record {
    pub(super) author: MemberId,
    pub(super) stamp: Hlc,
    pub(super) runs: Vec<Run>,
    pub(super) deletes: Vec<Range>,
}

impl Record {
    pub(super) fn of(edit: &Edit) -> Record {
        Record {
            author: edit.author,
            stamp: edit.stamp,
            runs: edit.runs().to_vec(),
            deletes: edit.deletes().to_vec(),
        }
    }

    /// Stamp order, as [`Edit::order`].
    pub(super) fn order(&self, id: OperationId) -> (Hlc, MemberId, OperationId) {
        (self.stamp, self.author, id)
    }
}

/// Bytes that are no rich-text state the core wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Corrupt;

const DOCUMENT: u64 = 1;
const EDITS: u64 = 2;
const CLIENTS: u64 = 3;
const PLACEHOLDERS: u64 = 4;
const PARKED: u64 = 5;

impl State {
    /// The document's whole state as a Yjs update, encoding v1, empty for a
    /// field nobody wrote: what a binding loads its `Y.Doc` from.
    pub fn document(&self) -> &[u8] {
        &self.document
    }

    /// Whether the document holds a node: one that no deletion removed.
    /// A field nobody wrote, and one whose every block was deleted, hold
    /// none (RFC 0013, "The first content").
    pub fn holds_content(&self) -> bool {
        super::document::holds_content(&self.document)
    }

    /// The canonical CBOR: `{1: document, 2: [[[change, position], author,
    /// stamp, [[client, clock, len, digest]…], [[client, clock, len]…]]…],
    /// 3: {client: nonce}, 4: [placeholders, as 2], 5: [[change, position],
    /// author, stamp]}`, operations in id order, key 4 only when the state
    /// holds a placeholder and key 5, the latest operation parked on the
    /// field, only when one parked. Not a wire format.
    pub fn bytes(&self) -> Vec<u8> {
        codec::encode(self)
    }

    /// Reads the bytes [`State::bytes`] wrote.
    pub fn from_bytes(bytes: &[u8]) -> Result<State, Corrupt> {
        codec::decode(bytes)
    }
}

impl fmt::Debug for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("State")
            .field("document", &Hidden)
            .field("size", &Size(self.document.len(), "bytes"))
            .field("edits", &self.edits.len())
            .field("clients", &self.clients.len())
            .field("placeholders", &self.placeholders.len())
            .field("parked", &self.parked.is_some())
            .finish()
    }
}
