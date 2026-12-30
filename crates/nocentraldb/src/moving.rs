//! Moving objects to another space (RFC 0016; NOC-475). A move is two
//! changes: the new space gets each object, with the same id and the values
//! the copy reads now, as a create, with `$movedFrom` naming the old space;
//! then the old space gets the move, operation 6, and keeps a trace. The
//! new space is written first, so that a stop between the two leaves a
//! duplicate, never a gap ("The new space first").
//!
//! Personal fields in a move come with NOC-477: until then an object that
//! holds a personal value is refused with `NotAllowed`, as RFC 0016 says.
//! A plugin's read is no value its write takes, so an object with a set
//! plugin field is refused with `NotAllowed` too, until a plugin can carry
//! its state (NOC-475).
//!
//! An object that holds a stored file moves with it (RFC 0022, "Moving and
//! copying an object"; pm, 2026-12-22, NOC-954): once the move's own
//! checks pass, and before anything is written, the relay copies each file
//! from the old space's store into the new space's, one after another
//! (`crate::moving_files`, `sync::session::copies`). A copy it refuses, an
//! upload it refused, a relay out of reach, or a connection that ends
//! ends the move unwritten. A file set while the copies run is copied once
//! more. A device that holds a file whole copies it into the new space's
//! store too, where it reads `here`; one that does not reads it `remote`
//! there. A move back copies them as any move does: the relay's copy of a
//! file the old space's store still holds costs nothing (NOC-581).

use std::collections::BTreeSet;

use ncdb_core::change::WriterModel;
use ncdb_core::field::FieldType;
use ncdb_core::ids::{ObjectId as CoreObjectId, SpaceId as CoreSpaceId};
use ncdb_core::membership::Role;
use ncdb_core::sealed_file::FileId;
use ncdb_core::view::{Field, FieldState};

use crate::db::{Inner, lock};
use crate::error::{Error, ErrorCode, storage};
use crate::id::{ObjectId, SpaceId};
use crate::members::{Notice, holds};
use crate::moving_files::{CopyNames, copy_files, copy_here, prepare_copies, stored_files};
use crate::object::Object;
use crate::space::{Space, not_stopped, writable, write_change};
use crate::tx::Transaction;
use crate::value::{Reference, Repr, Value};

/// What [`Space::move_objects`] returns (RFC 0016, "The SDK call and its
/// notice").
#[derive(Debug)]
pub struct Moved {
    /// [`NoticeCode::ObjectMoved`](crate::NoticeCode): what the move does
    /// not do.
    pub notice: Notice,
    /// The ids of the moved objects in the new space, in the order given:
    /// each object's own id, and for an edge whose ends the move writes
    /// with the new space, the id those ends derive there (RFC 0018, "An
    /// end that moves").
    pub ids: Vec<ObjectId>,
    /// How many links, one or of many, were cleared in the new space
    /// because their target was not moved along.
    pub cleared_links: usize,
    /// The fields that held a conflict, which the move resolved to the
    /// winning value: each object id with the field's name.
    pub conflicts: Vec<(ObjectId, String)>,
}

impl Space {
    /// Moves `objects`, read from this space, to `destination`: the same
    /// ids, with the values this copy reads now (RFC 0016, "What a move
    /// is"). The destination's change is written first, then this space's
    /// move; this space then keeps a trace of each object, which reads as
    /// moved and shows no fields.
    ///
    /// A link to an object moved along stays; one to an object left
    /// behind is cleared and counted. A reference to an object moved along
    /// names the new space; any other reference stays as it is (RFC 0018,
    /// "When the source or the target moves").
    ///
    /// Refused, with nothing written: an object of another space, one
    /// already moved, one named twice, or a destination that is this space
    /// (`InvalidValue`); an object this copy does not hold (`NotFound`); a
    /// member that may not write in either space (`NotAllowed`,
    /// `NotMember`); a destination of another model
    /// (`SpaceOfAnotherModel`); and, until NOC-477, an object that holds a
    /// personal value, or a set plugin field (`NotAllowed`).
    ///
    /// Once those checks pass, the relay copies each stored file the
    /// objects hold into the new space's store, one after another,
    /// uploading one whose upload is open first, and a device that holds a
    /// file keeps a copy of its own there. Refused, with nothing written
    /// but the copies done so far, which a move again finds there: a copy
    /// or an upload the relay
    /// refuses for the new space's quota (`FileQuota`), because the member
    /// may not read the one space or write the other (`NotAllowed`), or as
    /// too large (`FileTooLarge`); and a relay out of reach, a connection
    /// that ends while the move waits, or a copy that keeps failing on the
    /// way (`Unavailable`).
    pub async fn move_objects(
        &self,
        objects: &[Object],
        destination: &Space,
    ) -> Result<Moved, Error> {
        // The move's own checks come before any copy (pm, 2026-12-22,
        // NOC-954).
        let mut copied: BTreeSet<FileId> = {
            let inner = lock(self.inner());
            let sources = checked(&inner, self.id(), destination.id(), objects)?;
            sources.iter().flat_map(stored_files).collect()
        };
        copy_files(self, destination, &copied).await?;
        // A file set while the copies ran is copied once more; set again,
        // the move gives up.
        let (prepared, names) = prepare_copies(self, destination.id().0, &copied).await?;
        let steps = self.move_objects_in_steps(objects, destination, true, &copied, &names)?;
        prepared.settle().await?;
        let missing = match steps {
            Steps::Moved(moved) => return Ok(moved),
            Steps::Missing(missing) => missing,
        };
        copy_files(self, destination, &missing).await?;
        copied.extend(missing);
        let (prepared, names) = prepare_copies(self, destination.id().0, &copied).await?;
        let steps = self.move_objects_in_steps(objects, destination, true, &copied, &names)?;
        prepared.settle().await?;
        match steps {
            Steps::Moved(moved) => Ok(moved),
            Steps::Missing(_) => Err(Error::new(
                ErrorCode::Unavailable,
                crate::texts::error::MOVE_FILES_CHANGED,
            )),
        }
    }

    /// [`Space::move_objects`], stopping after the new space's change
    /// when `finish` is false, as a device that stops between the two
    /// changes (`crate::moving_tests`). Only a test asks for that; every
    /// other caller finishes the move. Writes nothing, and says which,
    /// when the objects hold a stored file that is not of `copied`.
    fn move_objects_in_steps(
        &self,
        objects: &[Object],
        destination: &Space,
        finish_now: bool,
        copied: &BTreeSet<FileId>,
        names: &CopyNames,
    ) -> Result<Steps, Error> {
        let (old, new) = (self.id(), destination.id());
        let mut inner = lock(self.inner());
        let sources = checked(&inner, old, new, objects)?;
        let files: BTreeSet<FileId> = sources.iter().flat_map(stored_files).collect();
        if !files.is_subset(copied) {
            return Ok(Steps::Missing(files.difference(copied).copied().collect()));
        }
        let moved: BTreeSet<CoreObjectId> = sources.iter().map(|o| o.id().0).collect();
        let model = inner.model.clone();
        let mut create = Transaction::new(&model);
        let mut cleared_links = 0;
        let mut conflicts = Vec::new();
        #[cfg(ncdb_rich_text)]
        let mut leased = Vec::new();
        let mut ids = Vec::with_capacity(sources.len());
        for object in &sources {
            // An edge whose ends the move rewrites takes the id they derive
            // in the new space (Carsten, 2026-11-29, NOC-622 Q1 A).
            let id = crate::edge::moved_id(&model, object, &moved, (old.0, new.0));
            ids.push(ObjectId(id));
            let mut carried = carried(&inner, object, &moved, (old, new))?;
            // The relay copied each stored file into the new space's store.
            let holder = crate::stored_file::Holder::of(&inner, new.0);
            carried.values = std::mem::take(&mut carried.values)
                .into_iter()
                .map(|(name, value)| (name, value.held_by(holder)))
                .collect();
            cleared_links += carried.cleared_links;
            // A move back: the new space holds the object as a trace, whose
            // move the create takes back, writing the difference to what it
            // held then (RFC 0016, "Moving back, and moving again").
            let back = crate::move_back::base(&inner, new.0, object, id)?;
            // Its written rich-text documents read as that space's did when
            // the object left, or the checks refused the move: that space
            // folds its own documents again, so none is written (NOC-581).
            #[cfg(ncdb_rich_text)]
            if back.is_some() {
                carried.documents.clear();
            }
            #[cfg(ncdb_rich_text)]
            for (name, document) in std::mem::take(&mut carried.documents) {
                let collection = object.collection();
                let re_created = crate::rich_text_copy::re_create(
                    &mut inner, new.0, collection, id, &name, &document,
                );
                let re_created = match re_created {
                    Ok(re_created) => re_created,
                    Err(error) => {
                        crate::rich_text_copy::release(&mut inner, &leased, false)?;
                        return Err(error);
                    }
                };
                carried.values.push((name, re_created.value.clone()));
                leased.push(re_created);
            }
            if let Some(base) = &back {
                let values = std::mem::take(&mut carried.values);
                carried.values = crate::move_back::difference(
                    &model,
                    object.collection(),
                    base,
                    values,
                    crate::stored_file::Holder::of(&inner, new.0),
                );
            }
            let values = carried
                .values
                .iter()
                .map(|(name, value)| (name.as_str(), value.clone()));
            create.create_at(object.collection(), id, values)?;
            create.moved_from(object.collection(), id, old.0);
            if let Some(base) = back {
                create.move_back(object.collection(), id, base);
            }
            conflicts.extend(conflicted(&inner, old.0, object, ObjectId(id))?);
        }
        // Only files the relay copied, as checked above.
        copy_here(&mut inner, old.0, &files, names)?;
        let pending: Vec<(String, CoreObjectId)> = sources
            .iter()
            .map(|object| (object.collection().to_owned(), object.id().0))
            .collect();
        // The record comes first: a stop at any point after it leaves a
        // record the next open finishes or drops (`resume`).
        inner
            .view
            .record_pending_moves(old.0, new.0, &pending)
            .map_err(storage)?;
        let by = writer(&inner);
        let written = write_change(&mut inner, new.0, create, by, |_| Ok(()));
        #[cfg(ncdb_rich_text)]
        crate::rich_text_copy::release(&mut inner, &leased, written.is_ok())?;
        written?;
        if finish_now {
            finish(&mut inner, old.0, new.0, &pending)?;
        }
        Ok(Steps::Moved(Moved {
            notice: Notice::OBJECT_MOVED,
            ids,
            cleared_links,
            conflicts,
        }))
    }
}

/// What [`Space::move_objects_in_steps`] did.
enum Steps {
    Moved(Moved),
    /// Nothing: the objects hold these stored files the relay did not
    /// copy.
    Missing(BTreeSet<FileId>),
}

/// The checks of a move of `objects` from `old` to `new`, each object read
/// again: the two spaces, the member's role in each, the objects
/// themselves (`sources`), and a move of a written rich-text field into a
/// space that already holds the object (NOC-581). Refused with what fails
/// first.
fn checked(
    inner: &Inner,
    old: SpaceId,
    new: SpaceId,
    objects: &[Object],
) -> Result<Vec<Object>, Error> {
    if old == new {
        return Err(Error::new(
            ErrorCode::InvalidValue,
            crate::texts::error::MOVE_INTO_ITS_OWN_SPACE,
        ));
    }
    for space in [old, new] {
        writable(inner, space)?;
        not_stopped(inner, space)?;
        let resolved = inner.spaces[&space.0].checks.resolved();
        holds(
            resolved,
            inner.member.key().id(),
            Role::Writer,
            crate::texts::part::DOING_WRITE,
        )?;
    }
    let sources = sources(inner, old.0, objects)?;
    let moved: BTreeSet<CoreObjectId> = sources.iter().map(|o| o.id().0).collect();
    for object in &sources {
        let id = crate::edge::moved_id(&inner.model, object, &moved, (old.0, new.0));
        #[cfg(ncdb_rich_text)]
        back_without_rich_text(inner, new.0, object, id)?;
    }
    Ok(sources)
}

/// The writer of a change by this database's lock (RFC 0002, "The
/// writer's model").
fn writer(inner: &Inner) -> WriterModel {
    inner.writer
}

/// Writes the old space's move of `objects` to `new`, then forgets their
/// pending record.
fn finish(
    inner: &mut Inner,
    old: CoreSpaceId,
    new: CoreSpaceId,
    objects: &[(String, CoreObjectId)],
) -> Result<(), Error> {
    let model = inner.model.clone();
    let mut leave = Transaction::new(&model);
    for (collection, id) in objects {
        leave.move_to(collection, *id, new)?;
    }
    let by = writer(inner);
    write_change(inner, old, leave, by, |_| Ok(()))?;
    let ids: Vec<CoreObjectId> = objects.iter().map(|(_, id)| *id).collect();
    inner.view.clear_pending_moves(old, &ids).map_err(storage)
}

/// Finishes the moves a stop cut off, when the database opens (RFC 0016,
/// "The new space first"): an object the new space holds live and the old one
/// holds live gets its move; any other pending record is dropped, since
/// either the move was written, or the new space never got the object and
/// nothing moved. A move this member may no longer write stays pending,
/// for a later open, and the open goes on.
pub(crate) fn resume(inner: &mut Inner) -> Result<(), Error> {
    let pending = inner.view.pending_moves().map_err(storage)?;
    let mut finish_now: std::collections::BTreeMap<
        (CoreSpaceId, CoreSpaceId),
        Vec<(String, CoreObjectId)>,
    > = Default::default();
    // The objects of each pair of spaces moved together, which an edge's
    // id in the new space depends on (`crate::edge::moved_id`).
    let mut together: std::collections::BTreeMap<
        (CoreSpaceId, CoreSpaceId),
        BTreeSet<CoreObjectId>,
    > = Default::default();
    for record in &pending {
        together
            .entry((record.old_space, record.new_space))
            .or_default()
            .insert(record.object);
    }
    for record in pending {
        let (old, new, object) = (record.old_space, record.new_space, record.object);
        let held =
            |space: ncdb_core::ids::SpaceId, id| Object::read(inner, space, &record.collection, id);
        let source = held(old, object)?;
        let live = source.as_ref().is_some_and(|o| o.moved_to().is_none());
        let id = match &source {
            Some(source) => {
                crate::edge::moved_id(&inner.model, source, &together[&(old, new)], (old, new))
            }
            None => object,
        };
        // Arrived means held live: on a move back the new space held the
        // object as a trace before its create (NOC-562).
        let arrived = held(new, id)?.is_some_and(|o| o.moved_to().is_none());
        if arrived && live {
            finish_now
                .entry((old, new))
                .or_default()
                .push((record.collection.clone(), object));
        } else {
            inner
                .view
                .clear_pending_moves(old, &[object])
                .map_err(storage)?;
        }
    }
    for ((old, new), objects) in finish_now {
        let allowed = writable(inner, crate::id::SpaceId(old))
            .and_then(|()| not_stopped(inner, crate::id::SpaceId(old)));
        if allowed.is_ok() {
            finish(inner, old, new, &objects)?;
        }
    }
    Ok(())
}

/// Moves `objects` of `space` to `destination`, stopping after the new
/// space's change: the pending record stays, as on a device that stops
/// between the two changes (`crate::moving_tests`).
#[cfg(test)]
pub(crate) fn move_without_finishing(
    space: &Space,
    objects: &[Object],
    destination: &Space,
) -> Result<Moved, Error> {
    match space.move_objects_in_steps(
        objects,
        destination,
        false,
        &BTreeSet::new(),
        &CopyNames::new(),
    )? {
        Steps::Moved(moved) => Ok(moved),
        Steps::Missing(_) => Err(Error::new(
            ErrorCode::Unavailable,
            crate::texts::error::MOVE_FILES_CHANGED,
        )),
    }
}

/// Each object of `objects`, read again from the view of `space`: refused
/// when it is of another space, named twice, not held, moved already, or
/// holds a personal value or a set plugin field.
fn sources(inner: &Inner, space: CoreSpaceId, objects: &[Object]) -> Result<Vec<Object>, Error> {
    let mut named = BTreeSet::new();
    objects
        .iter()
        .map(|object| {
            let id = object.id();
            let invalid = |text: String| Err(Error::new(ErrorCode::InvalidValue, text));
            if object.space().0 != space {
                return invalid(crate::texts::error::move_of_another_space(
                    id,
                    object.space(),
                ));
            }
            if !named.insert(id) {
                return invalid(crate::texts::error::move_named_twice(id));
            }
            let Some(read) = Object::read(inner, space, object.collection(), id.0)? else {
                return Err(Error::new(
                    ErrorCode::NotFound,
                    crate::texts::error::no_such_object(id, object.collection()),
                ));
            };
            if read.moved_to().is_some() {
                return invalid(crate::texts::error::move_already_moved(id));
            }
            let personal = read.fields().iter().any(|(name, value)| {
                value.is_some() && inner.model.person(read.collection(), name).is_some()
            });
            if personal {
                return Err(Error::new(
                    ErrorCode::NotAllowed,
                    crate::texts::error::move_personal_later(id),
                ));
            }
            let fields = &inner.model.collections[read.collection()];
            let plugin = read.fields().iter().find(|(name, value)| {
                value.is_some() && matches!(fields.get(*name), Some(Field::Plugin(_)))
            });
            if let Some((name, _)) = plugin {
                return Err(Error::new(
                    ErrorCode::NotAllowed,
                    crate::texts::error::move_plugin_later(id, name),
                ));
            }
            Ok(read)
        })
        .collect()
}

/// What the new space's create of one object is written with.
struct Carried {
    values: Vec<(String, Value)>,
    cleared_links: usize,
    /// Each written rich-text field and its document, which the move
    /// re-creates in the new space (RFC 0016, "Its rich-text fields").
    #[cfg(ncdb_rich_text)]
    documents: Vec<(String, Vec<u8>)>,
}

/// The values of `object` in the new space: each set field; a link to an
/// object of `moved`, or none; a reference to an object of `moved` in the
/// old space with the new space, and any other reference as written (RFC
/// 0018, "When the source or the target moves"); and the documents of its
/// written rich-text fields. `old` and `new` are the move's two spaces.
fn carried(
    inner: &Inner,
    object: &Object,
    moved: &BTreeSet<CoreObjectId>,
    (old, new): (SpaceId, SpaceId),
) -> Result<Carried, Error> {
    let fields = &inner.model.collections[object.collection()];
    let kept = |value: &Value| match value.0 {
        Repr::Id(target) if moved.contains(&target.0) => Some(value.clone()),
        _ => None,
    };
    let mut carried = Carried {
        values: Vec::new(),
        cleared_links: 0,
        #[cfg(ncdb_rich_text)]
        documents: Vec::new(),
    };
    for (name, value) in object.fields() {
        // A plugin field whose type no plugin implements is in no model and
        // reads unset: nothing to carry.
        let Some(field) = fields.get(name) else {
            continue;
        };
        // A rich-text field reads no value: its document is re-created.
        #[cfg(ncdb_rich_text)]
        if matches!(field, Field::RichText(_)) {
            let document = object.rich_text_document(inner, name)?;
            if !document.is_empty() {
                carried.documents.push((name.clone(), document));
            }
        }
        let Some(value) = value else { continue };
        let elements = match &value.0 {
            Repr::List(elements) => elements.as_slice(),
            _ => &[],
        };
        let written = match field {
            Field::Basic(_) => Some(value.clone()),
            Field::Ref(_) => Some(match value.0 {
                Repr::Ref(target) if target.space == old && moved.contains(&target.id.0) => {
                    Value::from(Reference::new(new, target.id))
                }
                _ => value.clone(),
            }),
            Field::Set(_) => (!elements.is_empty()).then(|| Value::add(elements.to_vec())),
            Field::Link(_) => {
                let target = kept(value);
                carried.cleared_links += usize::from(target.is_none());
                target
            }
            Field::Links(_) => {
                let targets: Vec<Value> = elements.iter().filter_map(kept).collect();
                carried.cleared_links += elements.len() - targets.len();
                (!targets.is_empty()).then(|| Value::add(targets))
            }
            Field::Plugin(_) => {
                return Err(Error::new(
                    ErrorCode::NotAllowed,
                    crate::texts::error::move_plugin_later(object.id(), name),
                ));
            }
            // `$person` is no field an object reads.
            Field::Person(_) => None,
            // A rich-text field reads no value; its document is taken
            // above.
            #[cfg(ncdb_rich_text)]
            Field::RichText(_) => None,
        };
        if let Some(written) = written {
            carried.values.push((name.clone(), written));
        }
    }
    Ok(carried)
}

/// Refuses a move of `object` into `space` when the copy of `space`
/// already holds the object and one of its rich-text fields was written:
/// re-creating the document there would show its text twice. A move back,
/// into a space that holds the object as a trace, goes through when each
/// written document reads as that space's did when the object left, since
/// that space folds its own document again (NOC-581). A document that
/// reads otherwise, one that cannot be compared, and a live copy, as after
/// two moves at once, stay refused until a move back writes only the
/// difference (Carsten, 2026-11-27, NOC-560; NOC-581).
#[cfg(ncdb_rich_text)]
fn back_without_rich_text(
    inner: &Inner,
    space: CoreSpaceId,
    object: &Object,
    id: CoreObjectId,
) -> Result<(), Error> {
    let Some(held) = Object::read(inner, space, object.collection(), id)? else {
        return Ok(());
    };
    let trace = held.moved_to().is_some();
    let fields = &inner.model.collections[object.collection()];
    for (name, field) in fields {
        let Field::RichText(_) = field else { continue };
        let document = object.rich_text_document(inner, name)?;
        if document.is_empty() || trace && unchanged(inner, space, object, id, name, &document) {
            continue;
        }
        return Err(Error::new(
            ErrorCode::NotAllowed,
            crate::texts::error::move_rich_text_back_later(object.id(), name),
        ));
    }
    Ok(())
}

/// Whether `document`, the rich-text field `name` of `object`, reads as the
/// copy of `space` read it, which holds the object as `id`, when the object
/// moved out: in the causal past of its winning move (NOC-562). Anything
/// the core cannot vouch for reads as changed.
#[cfg(ncdb_rich_text)]
fn unchanged(
    inner: &Inner,
    space: CoreSpaceId,
    object: &Object,
    id: CoreObjectId,
    name: &str,
    document: &[u8],
) -> bool {
    use ncdb_core::rich_text::same::{Same, same};
    let (Some(state), Some(log)) = (inner.spaces.get(&space), inner.view.log(space)) else {
        return false;
    };
    let mut frames = inner.view.stored_frames();
    let before = ncdb_core::moves::rich_text_before_move(
        log,
        &state.checks,
        &mut frames,
        &inner.model,
        object.collection(),
        id,
        name,
    );
    if frames.finish().is_err() {
        return false;
    }
    before.is_ok_and(|before| same(before.document(), document) == Same::Same)
}

/// The fields of `object` whose basic value, link or reference holds a
/// conflict in the copy of `space`, or whose rich-text document holds a
/// lost operation: the move writes their winning values (RFC 0016,
/// "Conflicts at the move", "Its rich-text fields"). Each is named with
/// `moved`, the object's id in the new space.
fn conflicted(
    inner: &Inner,
    space: CoreSpaceId,
    object: &Object,
    moved: ObjectId,
) -> Result<Vec<(ObjectId, String)>, Error> {
    let Some(row) = inner
        .view
        .get(space, object.collection(), object.id().0)
        .map_err(storage)?
    else {
        return Ok(Vec::new());
    };
    let fields = &inner.model.collections[object.collection()];
    Ok(row
        .fields
        .iter()
        .filter(|(name, state)| match fields.get(*name) {
            Some(Field::Basic(t)) => {
                matches!(state, FieldState::Basic(s) if !t.read(s).conflicts.is_empty())
            }
            Some(Field::Link(t)) => {
                matches!(state, FieldState::Basic(s) if !t.read(s).conflicts.is_empty())
            }
            Some(Field::Ref(t)) => {
                matches!(state, FieldState::Basic(s) if !t.read(s).conflicts.is_empty())
            }
            #[cfg(ncdb_rich_text)]
            Some(Field::RichText(t)) => {
                matches!(state, FieldState::RichText(s) if !t.read(s).lost.is_empty())
            }
            // Sets and links of many keep every element; the person field
            // and a plugin's state hold no conflict the move writes the
            // winner of.
            Some(Field::Set(_) | Field::Links(_) | Field::Person(_) | Field::Plugin(_)) | None => {
                false
            }
        })
        .map(|(name, _)| (moved, name.clone()))
        .collect())
}
