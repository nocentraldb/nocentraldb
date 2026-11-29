//! Rich text, the field type `ncdb/richText` at rule 1 (RFC 0013,
//! `docs/rfc/0013-rich-text.md`): one Yjs document per object and field,
//! changed by operation 5, the rich-text update, and folded with Yrs.
//!
//! It is built only with the compiler cfg `ncdb_rich_text`, which the
//! project's own CI and the build of the npm package `@nocentraldb/sdk`
//! set (NOC-606); a crate built without it, as from crates.io, leaves the
//! fold off. Without it, a rich-text field's operations park as "unknown
//! type" and are kept. Until a dependency update, the fold parks an update
//! by a member of another account than the space's creating account
//! (RFC 0013, "Authors of another account, until a dependency update").
//!
//! The fold (RFC 0013, "Folding"): decoding checks the update's format and
//! its client ids ([`edit`]); Yrs applies it to the field's document, in
//! any order of arrival, keeping content whose dependencies have not
//! arrived as pending; the state records what each operation added and
//! deleted, from which its outcome follows ([`outcome`]). Of two operations
//! that give one item id different content, the earlier in stamp order
//! keeps it ([`RichText::fit`]).
//!
//! Un-folding (RFC 0013, "Un-folding a rejected change"): a rejected
//! operation is placed in the field as deleted placeholders, without its
//! delete set ([`RichText::place`]). A placeholder gives way to every
//! operation the field takes that adds one of its ids, and of two
//! placeholders that give one id different content, the earlier in stamp
//! order keeps it ([`RichText::fit_placeholder`]).

pub mod anchor;
mod client_id;
mod document;
mod edit;
mod outcome;
mod placeholder;
pub mod read;
mod state;
pub mod update;

use std::collections::BTreeSet;
use std::fmt;

pub use client_id::client_id;
pub use edit::{Edit, UPDATE};
pub use state::{Corrupt, State};

use crate::change::Operation;
use crate::field::{FieldType, Outcome};
use crate::field_op::{Encoding, Origin};
use crate::ids::OperationId;
use crate::log::OperationParkReason;
use crate::redact::Size;
use state::Record;
use update::Run;

/// The field type `ncdb/richText`, rule 1. It takes no configuration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RichText;

/// What the app reads from a rich-text field (RFC 0013, "Reading"): the
/// document as Markdown, as plain text, as a tree and as the references
/// its mentions hold ([`read`]), and the operations that lost.
#[derive(Clone, PartialEq)]
pub struct Read {
    /// The document as Markdown, as [`read::markdown`].
    pub markdown: String,
    /// The document as plain text, as [`read::text`].
    pub text: String,
    /// The document as ProseMirror JSON, as [`read::tree`].
    pub tree: ncdb_plugin::Data,
    /// The references its mentions hold, as [`read::mentions`].
    pub mentions: Vec<read::Mention>,
    /// The operations whose outcome is lost: `$conflicts` names the field
    /// while there is one.
    pub lost: BTreeSet<OperationId>,
}

impl fmt::Debug for Read {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Read")
            .field("markdown", &Size(self.markdown.len(), "bytes <redacted>"))
            .field("text", &Size(self.text.len(), "bytes <redacted>"))
            .field("tree", &self.tree)
            .field("mentions", &Size(self.mentions.len(), "<redacted>"))
            .field("lost", &self.lost)
            .finish()
    }
}

/// Whether an operation fits a state by the rule for the same id twice
/// (RFC 0013, "The same id twice").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fit {
    /// It gives no id the state holds different content.
    Fits,
    /// An earlier operation the state holds gives one of its ids other
    /// content: it parks as "malformed arguments".
    Later,
    /// It is earlier than these operations the state holds, which give one
    /// of its ids other content, or it adds an id these placeholders hold:
    /// they park or give way, and the field folds again without them.
    Displaces(Vec<OperationId>),
}

impl RichText {
    /// Whether `edit` fits `state` by the rule for the same id twice.
    pub fn fit(&self, state: &State, edit: &Edit) -> Fit {
        let mut displaced = Vec::new();
        for (id, record) in &state.edits {
            if *id == edit.id || !conflict(&record.runs, edit.runs()) {
                continue;
            }
            if record.order(*id) < edit.order() {
                return Fit::Later;
            }
            displaced.push(*id);
        }
        // A placeholder gives way to every operation that adds one of its
        // ids, its own operation's included.
        for (id, record) in &state.placeholders {
            if placeholder::overlap(&record.runs, edit.runs()) {
                displaced.push(*id);
            }
        }
        match displaced.is_empty() {
            true => Fit::Fits,
            false => Fit::Displaces(displaced),
        }
    }

    /// Whether `edit`, an operation of a rejected change, fits `state` as
    /// placeholders: [`Fit::Later`] when an operation the state took adds
    /// one of its ids, or an earlier placeholder gives one of them other
    /// content; [`Fit::Displaces`] the later placeholders that do.
    pub fn fit_placeholder(&self, state: &State, edit: &Edit) -> Fit {
        if state
            .edits
            .values()
            .any(|record| placeholder::overlap(&record.runs, edit.runs()))
        {
            return Fit::Later;
        }
        let mut displaced = Vec::new();
        for (id, record) in &state.placeholders {
            if *id == edit.id || !conflict(&record.runs, edit.runs()) {
                continue;
            }
            if record.order(*id) < edit.order() {
                return Fit::Later;
            }
            displaced.push(*id);
        }
        match displaced.is_empty() {
            true => Fit::Fits,
            false => Fit::Displaces(displaced),
        }
    }

    /// Places `edit`, an operation of a rejected change, in `state`: its
    /// items as deleted placeholders, without its delete set. One that
    /// does not fit, or that Yrs refuses, leaves the state as it was; one
    /// that displaces others is placed, and the caller folds the field
    /// again without them.
    pub fn place(&self, state: &mut State, edit: &Edit) {
        if state.placeholders.contains_key(&edit.id)
            || self.fit_placeholder(state, edit) == Fit::Later
        {
            return;
        }
        let Ok(update) = placeholder::update(&edit.update, edit.runs()) else {
            return;
        };
        let Ok(document) = document::apply(&state.document, &update, &mut state.loaded.0) else {
            return;
        };
        state.document = document;
        state.placeholders.insert(edit.id, Record::of(edit));
        state
            .clients
            .extend(edit.clients.iter().map(|(c, n)| (*c, *n)));
    }

    /// Records in `state` that `edit` parked on the field, when it is the
    /// latest in stamp order to have parked.
    pub fn note_parked(&self, state: &mut State, edit: &Edit) {
        if state.parked.is_none_or(|parked| parked < edit.order()) {
            state.parked = Some(edit.order());
        }
    }

    /// Whether `edit` is earlier in stamp order than an operation the
    /// state folded, holds as placeholders, or recorded as parked: then
    /// the view folds the field again in stamp order (RFC 0013,
    /// "Folding").
    pub fn later_than(&self, state: &State, edit: &Edit) -> bool {
        let order = edit.order();
        state.parked.is_some_and(|parked| parked > order)
            || state
                .edits
                .iter()
                .chain(&state.placeholders)
                .any(|(id, record)| *id != edit.id && record.order(*id) > order)
    }

    /// Whether `placeholder`, an operation of a rejected change, gives way
    /// to one of `edits`, because one adds one of its ids: then it is not
    /// placed (RFC 0013, "Un-folding a rejected change").
    pub fn gives_way(&self, placeholder: &Edit, edits: &[Edit]) -> bool {
        edits.iter().any(|edit| {
            edit.id != placeholder.id && placeholder::overlap(edit.runs(), placeholder.runs())
        })
    }

    /// Applies `edit` to `state`, or says why it parks: an edit that is
    /// later than one giving its ids other content, or one Yrs refuses.
    /// An edit the state holds changes nothing. One that displaces others
    /// is applied; the caller folds the field again without them.
    pub fn try_apply(&self, state: &mut State, edit: &Edit) -> Result<(), OperationParkReason> {
        if state.edits.contains_key(&edit.id) {
            return Ok(());
        }
        if self.fit(state, edit) == Fit::Later {
            return Err(OperationParkReason::MalformedArguments);
        }
        state.document = document::apply(&state.document, &edit.update, &mut state.loaded.0)
            .map_err(|_| OperationParkReason::MalformedArguments)?;
        state.edits.insert(edit.id, Record::of(edit));
        state
            .clients
            .extend(edit.clients.iter().map(|(c, n)| (*c, *n)));
        Ok(())
    }
}

/// Whether two operations give one id different content: their runs
/// overlap, other than in equal runs of equal content.
fn conflict(held: &[Run], new: &[Run]) -> bool {
    held.iter().any(|a| {
        new.iter().any(|b| {
            a.range.client == b.range.client
                && a.range.clock < b.range.end()
                && b.range.clock < a.range.end()
                && a != b
        })
    })
}

impl FieldType for RichText {
    type State = State;
    type Operation = Edit;
    type Read = Read;

    fn apply(&self, state: &mut State, edit: &Edit) {
        // An edit that parks never enters the state.
        let _ = self.try_apply(state, edit);
    }

    fn state_bytes(&self, state: &State) -> Vec<u8> {
        state.bytes()
    }

    fn read(&self, state: &State) -> Read {
        let read::Reads {
            markdown,
            text,
            tree,
            mentions,
        } = read::all(state);
        Read {
            markdown,
            text,
            tree,
            mentions,
            lost: outcome::lost(state),
        }
    }

    fn outcome(&self, state: &State, id: OperationId) -> Option<Outcome> {
        outcome::of(state, id)
    }
}

impl Encoding for RichText {
    fn arguments(&self, edit: &Edit) -> (u64, crate::cbor::Value) {
        (UPDATE, edit::arguments(edit))
    }

    fn decode(&self, operation: &Operation, origin: Origin) -> Result<Edit, OperationParkReason> {
        edit::decode(operation, origin)
    }
}
