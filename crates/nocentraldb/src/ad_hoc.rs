//! Ad-hoc spaces for sub-agents (NOC-318; RFC 0003, "Sub-agents get an
//! ad-hoc space"; RFC 0009, "Sub-agents and ad-hoc spaces"). A parent
//! creates a space with a fresh key and copies into it only the objects a
//! task needs, as new objects with fresh ids, so that the sub-agent never
//! learns a source's id. The parent's database keeps, on the parent only,
//! which object each copy came from (`ncdb_core::view::AdHocCopy`), and
//! finds it with [`Space::source_of`] and [`Space::copy_of`].
//!
//! What the owner decided on NOC-320 (Carsten, 2026-11-15):
//!
//! - Q4: the call returns each source and its copy, and the lookups find
//!   them later.
//! - Q6: a copied link points to the copy of its target, or is cleared.
//! - Q7: copies may come from several spaces; a deleted object is refused.
//! - Q3 and Q8: `local` and `personal` wait for tickets of their own, so
//!   both are refused for now, and personal fields are not copied.

use std::collections::{BTreeMap, BTreeSet};

use ncdb_core::ids::{ObjectId as CoreObjectId, SpaceId as CoreSpaceId};
use ncdb_core::view::{AdHocCopy, Field};

use crate::db::{Inner, lock};
use crate::error::{Error, ErrorCode, storage};
use crate::id::{ObjectId, SpaceId};
use crate::members::Notice;
use crate::object::Object;
use crate::space::{Space, Spaces, create_space_with, write_change};
use crate::tx::Transaction;
use crate::value::{Reference, Repr, Value};

/// The options of [`Spaces::create_ad_hoc`] (RFC 0009, "Sub-agents and
/// ad-hoc spaces").
#[derive(Clone, Debug, Default)]
pub struct AdHoc {
    /// The objects to copy, read from any space of this database; each
    /// becomes a new object of the ad-hoc space.
    pub copy: Vec<Object>,
    /// Copies the personal fields too. Not yet: refused with `NotAllowed`
    /// until an erasure reaches a copy in another space (NOC-320 Q8).
    pub personal: bool,
    /// Keeps the space off the relay. Not yet: refused with `NotAllowed`
    /// until a ticket of its own (NOC-320 Q3).
    pub local: bool,
}

/// What [`Spaces::create_ad_hoc`] returns.
#[derive(Debug)]
pub struct AdHocCreated {
    /// The ad-hoc space.
    pub space: Space,
    /// [`NoticeCode::AdHocSpaceCreated`](crate::NoticeCode): the space
    /// limits what the sub-agent can decrypt, not what a process running
    /// as the same user can read.
    pub notice: Notice,
    /// Each source and its copy, in the order of [`AdHoc::copy`].
    pub copies: Vec<(ObjectId, ObjectId)>,
    /// How many links, one or of many, were cleared because their target
    /// was not copied.
    pub cleared_links: usize,
    /// How many set plugin fields were not copied: a plugin's read is no
    /// intent its `write` takes, so a copy leaves them unset.
    pub plugin_fields_not_copied: usize,
}

/// One source, read again under the lock, and the id of its copy.
struct Source {
    object: Object,
    copy: CoreObjectId,
    /// For an edge, the ends of its copy (`crate::edge::copied_ends`).
    ends: Option<[(CoreSpaceId, CoreObjectId); 2]>,
}

/// Gives each copied edge the id its ends in the ad-hoc space `ad_hoc`
/// derive, so that a later create of the pair there finds it (Carsten,
/// 2026-11-29, NOC-622 Q4 A), and returns each source, by its space and
/// id, with the id of its copy. Two edges whose copies would be one are
/// refused with `InvalidValue`.
fn edge_ids(
    model: &ncdb_core::view::Model,
    sources: &mut [Source],
    ad_hoc: CoreSpaceId,
) -> Result<BTreeMap<(CoreSpaceId, CoreObjectId), CoreObjectId>, Error> {
    let key = |source: &Source| (source.object.space().0, source.object.id().0);
    let mut copies: BTreeMap<_, _> = sources.iter().map(|s| (key(s), s.copy)).collect();
    let mut edges: BTreeMap<(String, CoreObjectId), ObjectId> = BTreeMap::new();
    for source in sources.iter_mut() {
        let Some(ends) = crate::edge::copied_ends(model, &source.object, &copies, ad_hoc) else {
            continue;
        };
        source.copy = crate::edge::id(source.object.collection(), ends);
        source.ends = Some(ends);
        let named = (source.object.collection().to_owned(), source.copy);
        if let Some(first) = edges.insert(named, source.object.id()) {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::ad_hoc_edge_twice(first, source.object.id()),
            ));
        }
        copies.insert(key(source), source.copy);
    }
    Ok(copies)
}

impl Spaces<'_> {
    /// Creates an ad-hoc space for a sub-agent: a space with a fresh key,
    /// which syncs as any other, and in one change a copy of each object of
    /// `options.copy`, as a new object with a fresh id (RFC 0003,
    /// "Sub-agents get an ad-hoc space"). The parent then adds the
    /// sub-agent with [`Members::add`](crate::Members::add).
    ///
    /// A copied link points to the copy of its target when that is copied
    /// too, and is cleared otherwise, so that no source id reaches the
    /// space. A copied reference names the copy of its target when that is
    /// copied too, and is cleared and counted as a link otherwise
    /// (NOC-676 C). Personal fields and plugin fields are not copied.
    ///
    /// A source this database does not hold is `NotFound`; a deleted one,
    /// or one named twice, `InvalidValue`; `personal` or `local`, and,
    /// until NOC-1018, a source that holds a stored file, `NotAllowed`. A
    /// refused call creates nothing.
    pub async fn create_ad_hoc(&self, options: AdHoc) -> Result<AdHocCreated, Error> {
        if options.personal {
            return Err(Error::new(
                ErrorCode::NotAllowed,
                crate::texts::error::AD_HOC_PERSONAL_LATER,
            ));
        }
        if options.local {
            return Err(Error::new(
                ErrorCode::NotAllowed,
                crate::texts::error::AD_HOC_LOCAL_LATER,
            ));
        }
        let mut inner = self.db.lock();
        let nonce = CoreObjectId::random().0;
        let ad_hoc = crate::space::space_id_of(&inner, &nonce);
        let model = inner.model.clone();
        let mut sources = sources(&inner, &options.copy)?;
        let copies = edge_ids(&model, &mut sources, ad_hoc)?;
        let mut cleared_links = 0;
        let mut plugin_fields_not_copied = 0;
        let mut all_copied = Vec::new();
        for source in &sources {
            let copied = values(&inner, source, &copies, ad_hoc)?;
            cleared_links += copied.cleared_links;
            plugin_fields_not_copied += copied.plugin_fields_not_copied;
            all_copied.push(copied);
        }

        crate::account::create(&mut inner)?;
        let model_id = inner.model_id;
        let space = create_space_with(&mut inner, model_id, nonce)?;
        let mut tx = Transaction::new(&model);
        #[cfg(ncdb_rich_text)]
        let mut leased = Vec::new();
        for (source, copied) in sources.iter().zip(all_copied) {
            #[cfg_attr(not(ncdb_rich_text), allow(unused_mut))]
            let mut values = copied.values;
            // Each written rich-text document is re-created in the copy,
            // under a client id this member leases there (RFC 0013,
            // "Moving and copying the object").
            #[cfg(ncdb_rich_text)]
            for (name, document) in copied.documents {
                let collection = source.object.collection();
                let re_created = crate::rich_text_copy::re_create(
                    &mut inner,
                    space,
                    collection,
                    source.copy,
                    &name,
                    &document,
                );
                let re_created = match re_created {
                    Ok(re_created) => re_created,
                    Err(error) => {
                        crate::rich_text_copy::release(&mut inner, &leased, false)?;
                        return Err(error);
                    }
                };
                values.push((name, re_created.value.clone()));
                leased.push(re_created);
            }
            let values = values
                .iter()
                .map(|(name, value)| (name.as_str(), value.clone()));
            tx.create_at(source.object.collection(), source.copy, values)?;
        }
        let writer = inner.writer;
        let written = write_change(&mut inner, space, tx, writer, |_| Ok(()));
        #[cfg(ncdb_rich_text)]
        crate::rich_text_copy::release(&mut inner, &leased, written.is_ok())?;
        written?;
        let recorded: Vec<AdHocCopy> = sources
            .iter()
            .map(|source| AdHocCopy {
                copy: source.copy,
                source_space: source.object.space().0,
                source: source.object.id().0,
            })
            .collect();
        inner
            .view
            .record_ad_hoc_copies(space, &recorded)
            .map_err(storage)?;
        crate::account::reconcile(&mut inner)?;
        Ok(AdHocCreated {
            space: Space::handle(self.db.inner.clone(), SpaceId(space)),
            notice: Notice::AD_HOC_SPACE_CREATED,
            copies: sources
                .iter()
                .map(|source| (source.object.id(), ObjectId(source.copy)))
                .collect(),
            cleared_links,
            plugin_fields_not_copied,
        })
    }
}

/// Each object of `copy`, read again from the view, with a fresh id for
/// its copy: refused when the database does not hold it, when it is
/// deleted, or when it is named twice.
fn sources(inner: &Inner, copy: &[Object]) -> Result<Vec<Source>, Error> {
    let mut named = BTreeSet::new();
    copy.iter()
        .map(|object| {
            let (space, id) = (object.space(), object.id());
            if !named.insert((space, id)) {
                return Err(Error::new(
                    ErrorCode::InvalidValue,
                    crate::texts::error::ad_hoc_source_twice(id),
                ));
            }
            let read = Object::read(inner, space.0, object.collection(), id.0)?;
            let Some(read) = read else {
                return Err(Error::new(
                    ErrorCode::NotFound,
                    crate::texts::error::ad_hoc_source_not_held(space, id),
                ));
            };
            if read.deleted() {
                return Err(Error::new(
                    ErrorCode::InvalidValue,
                    crate::texts::error::ad_hoc_source_deleted(id),
                ));
            }
            // The relay's copy of a stored file into an ad-hoc space comes with NOC-1018.
            if crate::moving_files::holds_stored_file(&read) {
                return Err(Error::new(
                    ErrorCode::NotAllowed,
                    crate::texts::error::move_stored_file_later(id),
                ));
            }
            Ok(Source {
                object: read,
                copy: CoreObjectId::random(),
                ends: None,
            })
        })
        .collect()
}

/// What a copy of one object is written with.
struct Copied {
    values: Vec<(String, Value)>,
    cleared_links: usize,
    plugin_fields_not_copied: usize,
    /// Each written rich-text field and its document, which the copy
    /// re-creates (RFC 0013, "Moving and copying the object").
    #[cfg(ncdb_rich_text)]
    documents: Vec<(String, Vec<u8>)>,
}

/// The values of the copy of `source`: each set field that is neither
/// personal nor of a plugin; a link to the copy of its target, or none;
/// an end of an edge as its copy's ends name it; a reference to the copy
/// of its target in the ad-hoc space `ad_hoc`, or none; and the
/// documents of its written rich-text fields.
fn values(
    inner: &Inner,
    source: &Source,
    copies: &BTreeMap<(CoreSpaceId, CoreObjectId), CoreObjectId>,
    ad_hoc: CoreSpaceId,
) -> Result<Copied, Error> {
    let object = &source.object;
    let collection = object.collection();
    let end = |name: &str| {
        let ends = inner.model.edges.get(collection)?;
        let at = ends.iter().position(|end| end == name)?;
        let (space, id) = source.ends?[at];
        Some(Value::from(Reference::new(SpaceId(space), ObjectId(id))))
    };
    let fields = &inner.model.collections[collection];
    let space = object.space().0;
    let copy_of = |value: &Value| match value.0 {
        Repr::Id(target) => copies
            .get(&(space, target.0))
            .map(|copy| Value::from(ObjectId(*copy))),
        _ => None,
    };
    let mut copied = Copied {
        values: Vec::new(),
        cleared_links: 0,
        plugin_fields_not_copied: 0,
        #[cfg(ncdb_rich_text)]
        documents: Vec::new(),
    };
    for (name, value) in object.fields() {
        // A plugin field whose type no plugin implements is in no model and
        // reads unset: nothing to copy.
        let Some(field) = fields.get(name) else {
            continue;
        };
        // A rich-text field reads no value: its document is re-created.
        #[cfg(ncdb_rich_text)]
        if matches!(field, Field::RichText(_)) {
            let document = object.rich_text_document(inner, name)?;
            if !document.is_empty() {
                copied.documents.push((name.clone(), document));
            }
        }
        let Some(value) = value else { continue };
        if inner.model.person(collection, name).is_some() {
            continue;
        }
        let elements = match &value.0 {
            Repr::List(elements) => elements.as_slice(),
            _ => &[],
        };
        let written = match field {
            Field::Basic(_) => Some(value.clone()),
            Field::Set(_) => (!elements.is_empty()).then(|| Value::add(elements.to_vec())),
            Field::Link(_) => {
                let target = copy_of(value);
                copied.cleared_links += usize::from(target.is_none());
                target
            }
            Field::Links(_) => {
                let targets: Vec<Value> = elements.iter().filter_map(copy_of).collect();
                copied.cleared_links += elements.len() - targets.len();
                (!targets.is_empty()).then(|| Value::add(targets))
            }
            // An end of an edge names its copy's ends (NOC-622 Q4 A). Any
            // other reference names the copy of its target when that is
            // copied too, and is cleared and counted otherwise, as a link
            // is (Carsten, 2026-11-29, NOC-676 C).
            Field::Ref(_) => end(name).or_else(|| {
                let target = match value.0 {
                    Repr::Ref(target) => copies.get(&(target.space.0, target.id.0)),
                    _ => None,
                };
                copied.cleared_links += usize::from(target.is_none());
                target.map(|copy| Value::from(Reference::new(SpaceId(ad_hoc), ObjectId(*copy))))
            }),
            Field::Plugin(_) => {
                copied.plugin_fields_not_copied += 1;
                None
            }
            // `$person` is no field an object reads.
            Field::Person(_) => None,
            // A rich-text field reads no value; its document is taken
            // above.
            #[cfg(ncdb_rich_text)]
            Field::RichText(_) => None,
        };
        if let Some(written) = written {
            copied.values.push((name.clone(), written));
        }
    }
    Ok(copied)
}

impl Space {
    /// The space and the id of the object that `copy`, an object of this
    /// ad-hoc space, was copied from, or `None` when this database made no
    /// such copy. Only the parent that created the space knows it: the
    /// mapping never syncs.
    pub async fn source_of(&self, copy: ObjectId) -> Result<Option<(SpaceId, ObjectId)>, Error> {
        let inner = lock(self.inner());
        let source = inner
            .view
            .ad_hoc_source_of(self.id().0, copy.0)
            .map_err(storage)?;
        Ok(source.map(|(space, id)| (SpaceId(space), ObjectId(id))))
    }

    /// The copy in this ad-hoc space of the object `source` of
    /// `source_space`, or `None` when this database copied no such object
    /// into it.
    pub async fn copy_of(
        &self,
        source_space: SpaceId,
        source: ObjectId,
    ) -> Result<Option<ObjectId>, Error> {
        let inner = lock(self.inner());
        let copy = inner
            .view
            .ad_hoc_copy_of(self.id().0, source_space.0, source.0)
            .map_err(storage)?;
        Ok(copy.map(ObjectId))
    }
}
