//! An agent's anchored edits of a rich-text field (RFC 0013, "An agent:
//! anchored edits" and "The Rust SDK"; NOC-464): [`Space::read_rich_text`]
//! reads the field's Markdown with a version, and [`RichTextEdit`] quotes
//! the Markdown read and gives what replaces it. The database keeps the
//! core's cache of read versions, in memory, for 10 minutes from a
//! version's last use (Carsten, 2026-11-27, NOC-566), and one client id
//! per field for the agent's edits, leased on its first edit and held
//! while the database is open, so that an agent's edits of one field go
//! through one lease in order.
//!
//! Built only with the compiler cfg `ncdb_rich_text` (NOC-468).
//!
//! [`Space::read_rich_text`]: crate::Space::read_rich_text

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use ncdb_core::rich_text::anchor::{self, Anchored, FieldKey, Version, Versions};
use ncdb_core::view::{FieldState, Lease};

use crate::db::Inner;
use crate::error::{Error, ErrorCode, storage};
use crate::id::{ObjectId, SpaceId};
use crate::rich_text::RichTextUpdate;
use crate::value::{Repr, Value};

/// How long the database holds a read version from its last use, in
/// milliseconds: 10 minutes (Carsten, 2026-11-27, NOC-566).
pub(crate) const VERSION_LIMIT: u64 = 10 * 60 * 1000;

/// What the database keeps of an agent's anchored edits: the core's cache
/// of read versions, the field each version was read from, and the
/// agent's lease of each field it edited.
pub(crate) struct Agent {
    versions: Versions,
    /// The field each held version was read from, with its last use, so
    /// that an edit goes only into that field.
    fields: BTreeMap<Version, (FieldKey, u64)>,
    leases: BTreeMap<FieldKey, Lease>,
    /// The clock of reads and edits, in milliseconds; tests move it.
    pub(crate) clock: Arc<dyn Fn() -> u64 + Send + Sync>,
}

impl Default for Agent {
    fn default() -> Agent {
        Agent {
            versions: Versions::new(VERSION_LIMIT),
            fields: BTreeMap::new(),
            leases: BTreeMap::new(),
            clock: Arc::new(crate::clock::now_millis),
        }
    }
}

impl fmt::Debug for Agent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Agent")
            .field("versions", &self.fields.len())
            .field("leases", &self.leases.len())
            .finish()
    }
}

impl Agent {
    /// Drops what it knows of the versions whose time has passed.
    fn expire(&mut self, now: u64) {
        self.fields
            .retain(|_, (_, used)| now < used.saturating_add(VERSION_LIMIT));
    }
}

/// A version of a rich-text field, as a read gives it: opaque, and held by
/// the database that read it for 10 minutes from its last use. Its `Debug`
/// output shows nothing of it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct RichTextVersion(pub(crate) Version);

// Only the bridge sends and receives a version as bytes.
#[cfg(any(test, feature = "bridge"))]
impl RichTextVersion {
    /// The version as 16 bytes, as the bridge sends it.
    pub(crate) fn to_bytes(self) -> [u8; 16] {
        self.0.0
    }

    /// The version of 16 bytes the bridge received.
    pub(crate) fn from_bytes(bytes: [u8; 16]) -> RichTextVersion {
        RichTextVersion(Version(bytes))
    }
}

impl fmt::Debug for RichTextVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RichTextVersion(..)")
    }
}

/// A rich-text field's Markdown with the version an agent edits it at, as
/// [`Space::read_rich_text`](crate::Space::read_rich_text) gives it. Its
/// `Debug` output shows sizes only: a document is content.
#[derive(Clone, PartialEq, Eq)]
pub struct RichTextReading {
    markdown: String,
    version: RichTextVersion,
}

impl RichTextReading {
    /// The document as Markdown, as `RichText::markdown` renders it; empty
    /// for a field nothing was written to. What the agent quotes from.
    pub fn markdown(&self) -> &str {
        &self.markdown
    }

    /// The version that [`RichTextEdit::at`] names.
    pub fn version(&self) -> &RichTextVersion {
        &self.version
    }
}

impl fmt::Debug for RichTextReading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RichTextReading")
            .field(
                "markdown",
                &format_args!("{} bytes [redacted]", self.markdown.len()),
            )
            .finish()
    }
}

/// An agent's anchored edits of a rich-text field, at the version it read
/// (RFC 0013, "An agent: anchored edits"): each quotes the Markdown read,
/// which must occur in it exactly once, and the edits of one value apply
/// in order, each seeing the ones before. Written with `Value::from(edit)`
/// into the field the version was read from, they become one change, the
/// smallest one: text by characters, marks by ranges, blocks by type, so
/// what the Markdown does not show stays untouched, and the change merges
/// with everything written since the read.
///
/// A refusal writes nothing: `AnchorNotFound`, `AnchorAmbiguous` and
/// `AnchorInsideMarkup` for a quote, `VersionExpired` for a version the
/// database no longer holds, `EditNotSupported` for an edit the core does
/// not make from Markdown yet, and `InvalidValue` for a version read from
/// another field. Its `Debug` output counts the edits and shows no text.
#[derive(Clone, PartialEq)]
pub struct RichTextEdit {
    pub(crate) version: RichTextVersion,
    pub(crate) edits: Vec<Anchored>,
    /// The client ids the agent's first lease of the field must not take:
    /// an edit waits under each in a page's outbox (RFC 0013, "When the
    /// page goes away: the outbox"; NOC-655). Only the bridge sets it.
    pub(crate) avoid: Vec<u64>,
}

impl RichTextEdit {
    /// No edits yet, at `version`.
    pub fn at(version: &RichTextVersion) -> RichTextEdit {
        RichTextEdit {
            version: *version,
            edits: Vec::new(),
            avoid: Vec::new(),
        }
    }

    /// Replaces the Markdown `quote` with the Markdown `replacement`. A
    /// quote that spans several blocks may also add, remove or reorder
    /// whole blocks within it; a block's type changes only when the
    /// replacement changes it. A replacement may add, move or drop an
    /// empty block tag, `<name></name>` on its own, when the field's
    /// vocabulary declares the name; any other tag it adds, moves or drops
    /// is refused with `EditNotSupported`.
    pub fn replace(mut self, quote: impl Into<String>, replacement: impl Into<String>) -> Self {
        self.edits.push(Anchored::Replace {
            quote: quote.into(),
            replacement: replacement.into(),
        });
        self
    }

    /// Adds the blocks of `markdown` after the top-level block that holds
    /// the end of `quote`, such as after a whole list when the quote ends
    /// in one of its items (Carsten, 2026-11-27, NOC-567).
    pub fn insert_after(mut self, quote: impl Into<String>, markdown: impl Into<String>) -> Self {
        self.edits.push(Anchored::InsertAfter {
            quote: quote.into(),
            markdown: markdown.into(),
        });
        self
    }

    /// Adds the blocks of `markdown` at the end of the document.
    pub fn append(mut self, markdown: impl Into<String>) -> Self {
        self.edits.push(Anchored::Append {
            markdown: markdown.into(),
        });
        self
    }
}

impl fmt::Debug for RichTextEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RichTextEdit")
            .field("edits", &self.edits.len())
            .finish()
    }
}

impl From<RichTextEdit> for Value {
    fn from(edit: RichTextEdit) -> Value {
        Value(Repr::Anchored(Box::new(edit)))
    }
}

/// Reads `field` of the object `object` of `collection` in `space` with a
/// version.
pub(crate) fn read(
    inner: &mut Inner,
    space: SpaceId,
    collection: &str,
    object: ObjectId,
    field: &str,
) -> Result<RichTextReading, Error> {
    let state = state(inner, space, collection, object, field)?;
    let key = key(space, collection, object, field);
    let now = (inner.agent.clock)();
    let agent = &mut inner.agent;
    agent.expire(now);
    let reading = agent.versions.read(key.clone(), &state, now);
    agent.fields.insert(reading.version, (key, now));
    Ok(RichTextReading {
        markdown: reading.markdown,
        version: RichTextVersion(reading.version),
    })
}

/// The update that makes `edit` in `field` of `object`, under the agent's
/// lease of the field, which this leases on the field's first edit.
pub(crate) fn update(
    inner: &mut Inner,
    space: SpaceId,
    collection: &str,
    object: ObjectId,
    field: &str,
    edit: &RichTextEdit,
) -> Result<Value, Error> {
    let key = key(space, collection, object, field);
    let now = (inner.agent.clock)();
    inner.agent.expire(now);
    let version = edit.version.0;
    let refused = |error: anchor::Error| refusal(collection, field, error);
    match inner.agent.fields.get(&version) {
        None => return Err(refused(anchor::Error::VersionUnknown)),
        Some((read_from, _)) if *read_from != key => {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::rich_text_version_of_another_field(field, collection),
            ));
        }
        Some(_) => {}
    }
    let lease = match inner.agent.leases.get(&key) {
        Some(lease) => *lease,
        None => {
            let member = inner.member.key().id();
            let lease = inner
                .view
                .lease_rich_text_avoiding(
                    member,
                    space.0,
                    collection,
                    object.0,
                    field,
                    None,
                    &edit.avoid,
                )
                .map_err(storage)?;
            inner.agent.leases.insert(key.clone(), lease);
            lease
        }
    };
    let mut moved = lease;
    let written = inner
        .agent
        .versions
        .edit_with(
            &version,
            &mut moved,
            inner.vocabularies.nodes(collection, field),
            &edit.edits,
            now,
        )
        .map_err(refused)?;
    inner.agent.leases.insert(key.clone(), moved);
    inner.agent.fields.insert(version, (key, now));
    Ok(RichTextUpdate {
        update: written.update,
        client: lease.client,
        nonce: lease.nonce,
    }
    .value())
}

/// Whether the agent's lease of `field` of `object` holds `client`: a
/// replay of a page's outbox must not write under it (RFC 0013, "When the
/// page goes away: the outbox"; NOC-655). Only the bridge replays an
/// outbox, so it is built with the bridge alone.
#[cfg(any(test, feature = "bridge"))]
pub(crate) fn holds(
    inner: &Inner,
    space: SpaceId,
    collection: &str,
    object: ObjectId,
    field: &str,
    client: u64,
) -> bool {
    inner
        .agent
        .leases
        .get(&key(space, collection, object, field))
        .is_some_and(|lease| lease.client == client)
}

/// Gives up the agent's lease of `field` of `object` after an edit was
/// made but its write failed: the cache holds the edit as written by that
/// lease, so a later edit through it would build on an edit no change
/// holds. The client id is never used again; the next edit leases another.
pub(crate) fn forget(
    inner: &mut Inner,
    space: SpaceId,
    collection: &str,
    object: ObjectId,
    field: &str,
) {
    inner
        .agent
        .leases
        .remove(&key(space, collection, object, field));
}

/// The SDK's error for the core's refusal of an anchored edit.
fn refusal(collection: &str, field: &str, error: anchor::Error) -> Error {
    use anchor::Error as Core;
    let code = match error {
        Core::AnchorNotFound { .. } => ErrorCode::AnchorNotFound,
        Core::AnchorAmbiguous { .. } => ErrorCode::AnchorAmbiguous,
        Core::AnchorInsideMarkup { .. } => ErrorCode::AnchorInsideMarkup,
        Core::VersionUnknown => ErrorCode::VersionExpired,
        Core::Unsupported { .. } => ErrorCode::EditNotSupported,
        Core::InvalidValue { .. } => ErrorCode::InvalidValue,
        // The SDK leases by the version's field, and a lease's edits only
        // through this cache: neither happens (NOC-565, the lease cases
        // stay internal).
        Core::LeaseMismatch | Core::LeaseBehind => ErrorCode::StorageFailed,
    };
    Error::new(
        code,
        crate::texts::error::anchored_edit_refused(field, collection, error),
    )
}

fn key(space: SpaceId, collection: &str, object: ObjectId, field: &str) -> FieldKey {
    FieldKey {
        space: space.0,
        object: object.0,
        collection: collection.to_owned(),
        field: field.to_owned(),
    }
}

/// The folded state of `field` of `object`: empty while nothing is
/// written. A field that is not rich text is `InvalidValue`, an object,
/// field or collection the copy does not hold `NotFound`.
fn state(
    inner: &Inner,
    space: SpaceId,
    collection: &str,
    object: ObjectId,
    field: &str,
) -> Result<ncdb_core::rich_text::State, Error> {
    // The same checks as the binding's read of the document.
    crate::rich_text::document(inner, space, collection, object, field)?;
    let row = inner
        .view
        .get(space.0, collection, object.0)
        .map_err(storage)?;
    Ok(match row.and_then(|mut row| row.fields.remove(field)) {
        Some(FieldState::RichText(state)) => state,
        _ => ncdb_core::rich_text::State::default(),
    })
}
