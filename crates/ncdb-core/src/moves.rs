//! Later edits (RFC 0016, "Later edits"): an operation on a moved object,
//! in the old space, that is not in the causal past of the move that won
//! ("Two moves at once"). Every member of the old space computes them from
//! the old space's folded changes alone, as it computes a concurrent loser
//! (RFC 0002, "A late change stays identifiable"): the causal past of a
//! change is what its dependencies reach, so every member finds the same
//! set in any order of arrival. A later edit is kept and folded onto the
//! trace; it never reaches the new space by itself, and the app carries it
//! over.
//!
//! A losing concurrent move is not a later edit: it is a conflict of the
//! move, which [`Object::moving`] reads. An operation in the winning move's
//! own change belongs to its past, as the mover wrote it with the move.

use std::collections::{BTreeMap, BTreeSet};

use crate::change::Operation;
use crate::clock::Hlc;
use crate::field_op::{self, Encoding, MOVE};
use crate::ids::{ChangeId, MemberId, ObjectId, OperationId};
use crate::log::{Frames, Log};
use crate::object::{MOVED_FROM, Object};
use crate::receive::Checks;
use crate::view::model::{Field, FieldState, Model};

/// One later edit: a folded operation of the old space on a moved object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaterEdit {
    /// The operation's id.
    pub id: OperationId,
    /// The member that signed its change.
    pub author: MemberId,
    /// Its change's clock.
    pub stamp: Hlc,
    /// The operation, as its change holds it.
    pub operation: Operation,
}

impl LaterEdit {
    /// What the operation takes from its change: its id, author and stamp.
    pub fn origin(&self) -> field_op::Origin {
        field_op::Origin {
            id: self.id,
            author: self.author,
            stamp: self.stamp,
        }
    }
}

/// The later edits of each moved object of `log`'s space, in clock order
/// (stamp, then author, then id). `checks` opens the folded changes,
/// which `frames` gives when the log released them; a change that no
/// longer opens counts for nothing. An object that is not moved, or whose
/// move was taken back, has none.
pub fn later_edits(
    log: &Log,
    checks: &impl Checks,
    frames: &mut impl Frames,
) -> BTreeMap<ObjectId, Vec<LaterEdit>> {
    let (folded, dependencies) = folded(log, checks, frames);
    let objects = objects_of(&folded);
    let mut later: BTreeMap<ObjectId, Vec<LaterEdit>> = BTreeMap::new();
    for (object, state) in &objects {
        if state.moved_to().is_none() {
            continue;
        }
        let winner = state.moving().value.expect("a moved object has a move").id;
        let past = causal_past(winner.change, &dependencies);
        let mut edits: Vec<LaterEdit> = folded
            .iter()
            .filter(|e| e.operation.object == *object && !past.contains(&e.id.change))
            .filter(|e| !is_move(&e.operation))
            .cloned()
            .collect();
        edits.sort_by_key(|e| (e.stamp, e.author, e.id));
        if !edits.is_empty() {
            later.insert(*object, edits);
        }
    }
    later
}

/// The state of each field of `object` that the causal past of its
/// winning move holds: what the copy read of the object when it moved
/// (RFC 0016, "Moving back, and moving again"). A move back writes its
/// values as the difference to these states, so it replaces what the
/// move saw, and a later edit, outside that past, stays a concurrent
/// write. Only basic values, links, references, sets and links of many
/// that are not personal are among them; an object that is not moved has
/// none. `model` gives each field's type.
pub fn fields_before_move(
    log: &Log,
    checks: &impl Checks,
    frames: &mut impl Frames,
    model: &Model,
    object: ObjectId,
) -> BTreeMap<String, FieldState> {
    let (folded, dependencies) = folded(log, checks, frames);
    let mut fields = BTreeMap::new();
    let Some(state) = objects_of(&folded).remove(&object) else {
        return fields;
    };
    if state.moved_to().is_none() {
        return fields;
    }
    let winner = state.moving().value.expect("a moved object has a move").id;
    let past = causal_past(winner.change, &dependencies);
    for edit in &folded {
        let operation = &edit.operation;
        let Some(name) = operation.field.as_deref() else {
            continue;
        };
        if operation.object != object
            || !past.contains(&edit.id.change)
            || model.person(&operation.collection, name).is_some()
        {
            continue;
        }
        let Some(field) = model.field(&operation.collection, name) else {
            continue;
        };
        let state = fields
            .entry(name.to_owned())
            .or_insert_with(|| field.empty());
        match (field, state) {
            (Field::Basic(t), FieldState::Basic(s)) => apply(t, s, edit),
            (Field::Link(t), FieldState::Basic(s)) => apply(t, s, edit),
            (Field::Ref(t), FieldState::Basic(s)) => apply(t, s, edit),
            (Field::Set(t), FieldState::Set(s)) => apply(t, s, edit),
            (Field::Links(t), FieldState::Set(s)) => apply(t, s, edit),
            _ => {}
        }
    }
    fields
}

/// Merges `edit` into `state`; an operation that parks changes nothing.
/// Why [`rich_text_before_move`] cannot vouch for the document a
/// rich-text field held when its object moved: a move back writes no
/// update for the field only when it can (NOC-581), and is refused
/// otherwise.
#[cfg(ncdb_rich_text)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsure {
    /// The object is not moved, or the field is no rich-text field.
    NotMoved,
    /// An operation on the field in the move's causal past parks, in the
    /// copy or in this fold.
    Parked,
    /// An operation there gives an item id other content than an earlier
    /// one did (RFC 0013, "The same id twice").
    Twice,
    /// A rejected change is in the move's causal past.
    Rejected,
}

/// The state of the rich-text field `name` of `object` in `collection`
/// that the causal past of the object's winning move holds: the document
/// the move saw and re-created in the new space (RFC 0016, "Moving back,
/// and moving again"; NOC-562). Its operations fold in stamp order from an
/// empty field, as the view folds the field again in that order. Anything
/// this fold could hold differently from the copy is [`Unsure`]: an
/// operation on the field that parks, in the copy or here, one that gives
/// an item id other content, and a rejected change in that past, whose
/// rich-text operations the copy keeps as placeholders.
#[cfg(ncdb_rich_text)]
pub fn rich_text_before_move(
    log: &Log,
    checks: &impl Checks,
    frames: &mut impl Frames,
    model: &Model,
    collection: &str,
    object: ObjectId,
    name: &str,
) -> Result<crate::rich_text::State, Unsure> {
    use crate::rich_text::Fit;
    let Some(Field::RichText(field_type)) = model.field(collection, name) else {
        return Err(Unsure::NotMoved);
    };
    let (folded, dependencies) = folded(log, checks, frames);
    let Some(state) = objects_of(&folded).remove(&object) else {
        return Err(Unsure::NotMoved);
    };
    if state.moved_to().is_none() {
        return Err(Unsure::NotMoved);
    }
    let winner = state.moving().value.expect("a moved object has a move").id;
    let past = causal_past(winner.change, &dependencies);
    for id in log.ids() {
        if past.contains(&id) && matches!(log.state(id), Some(crate::log::State::Rejected(_))) {
            return Err(Unsure::Rejected);
        }
    }
    let on_field = |operation: &Operation| {
        operation.object == object
            && operation.collection == collection
            && operation.field.as_deref() == Some(name)
    };
    if parked_on(log, checks, frames, &on_field)
        .iter()
        .any(|change| past.contains(change))
    {
        return Err(Unsure::Parked);
    }
    let mut edits: Vec<&LaterEdit> = folded
        .iter()
        .filter(|edit| past.contains(&edit.id.change) && on_field(&edit.operation))
        .collect();
    edits.sort_by_key(|e| (e.stamp, e.author, e.id));
    let mut document = crate::rich_text::State::default();
    for edit in edits {
        let decoded = field_type
            .decode(&edit.operation, edit.origin())
            .map_err(|_| Unsure::Parked)?;
        if field_type.fit(&document, &decoded) != Fit::Fits {
            return Err(Unsure::Twice);
        }
        field_type
            .try_apply(&mut document, &decoded)
            .map_err(|_| Unsure::Parked)?;
    }
    Ok(document)
}

/// The changes of `log` that hold a parked operation `on` takes.
#[cfg(ncdb_rich_text)]
fn parked_on(
    log: &Log,
    checks: &impl Checks,
    frames: &mut impl Frames,
    on: &impl Fn(&Operation) -> bool,
) -> BTreeSet<ChangeId> {
    let mut changes = BTreeSet::new();
    for (id, parked) in log.folded_sealed() {
        if parked.is_empty() {
            continue;
        }
        let Some(change) = log.change(id, frames) else {
            continue;
        };
        let Ok(payload) = checks.open_folded(&change) else {
            changes.insert(id);
            continue;
        };
        let positions: BTreeSet<u64> = parked.iter().map(|p| p.position).collect();
        if (0..)
            .zip(&payload.operations)
            .any(|(position, operation)| positions.contains(&position) && on(operation))
        {
            changes.insert(id);
        }
    }
    changes
}

fn apply<T: Encoding>(field_type: &T, state: &mut T::State, edit: &LaterEdit) {
    if let Ok(op) = field_type.decode(&edit.operation, edit.origin()) {
        field_type.apply(state, &op);
    }
}

/// Every operation of `log`'s folded changes that the fold did not park,
/// with each change's dependencies. `checks` opens the changes, which
/// `frames` gives when the log released them; a change that no longer
/// opens counts for nothing.
fn folded(
    log: &Log,
    checks: &impl Checks,
    frames: &mut impl Frames,
) -> (Vec<LaterEdit>, BTreeMap<ChangeId, BTreeSet<ChangeId>>) {
    let mut dependencies: BTreeMap<ChangeId, BTreeSet<ChangeId>> = BTreeMap::new();
    let mut folded = Vec::new();
    for (id, parked) in log.folded_sealed() {
        let Some(change) = log.change(id, frames) else {
            continue;
        };
        let Ok(payload) = checks.open_folded(&change) else {
            continue;
        };
        let parked: BTreeSet<u64> = parked.iter().map(|p| p.position).collect();
        for (position, operation) in (0..).zip(payload.operations) {
            if !parked.contains(&position) {
                folded.push(LaterEdit {
                    id: change.operation_id(position),
                    author: change.header().author,
                    stamp: payload.clock,
                    operation,
                });
            }
        }
        dependencies.insert(change.id(), payload.dependencies);
    }
    (folded, dependencies)
}

/// Each object of `log`'s space that any folded move names, with what the
/// copy holds of it: its creates, its deletion and its move, whose
/// conflicts are the moves that lost (RFC 0016, "Two moves at once"). An
/// object whose move was taken back is among them, and reads as not moved.
/// `frames` gives the folded changes the log released.
pub fn moved_objects(
    log: &Log,
    checks: &impl Checks,
    frames: &mut impl Frames,
) -> BTreeMap<ObjectId, Object> {
    let mut folded = Vec::new();
    for (id, parked) in log.folded_sealed() {
        let Some(change) = log.change(id, frames) else {
            continue;
        };
        let Ok(payload) = checks.open_folded(&change) else {
            continue;
        };
        let parked: BTreeSet<u64> = parked.iter().map(|p| p.position).collect();
        for (position, operation) in (0..).zip(payload.operations) {
            if !parked.contains(&position) && operation.field.is_none() {
                folded.push(LaterEdit {
                    id: change.operation_id(position),
                    author: change.header().author,
                    stamp: payload.clock,
                    operation,
                });
            }
        }
    }
    let moved: BTreeSet<ObjectId> = folded
        .iter()
        .filter(|e| e.operation.op == MOVE)
        .map(|e| e.operation.object)
        .collect();
    let mut objects = objects_of(&folded);
    objects.retain(|object, _| moved.contains(object));
    objects
}

/// The objects the object operations among `folded` make.
fn objects_of(folded: &[LaterEdit]) -> BTreeMap<ObjectId, Object> {
    let mut objects: BTreeMap<ObjectId, Object> = BTreeMap::new();
    for edit in folded.iter().filter(|e| e.operation.field.is_none()) {
        let origin = field_op::Origin {
            id: edit.id,
            author: edit.author,
            stamp: edit.stamp,
        };
        if let Ok(operation) = field_op::decode_object(&edit.operation, origin) {
            objects
                .entry(edit.operation.object)
                .or_default()
                .apply(&operation);
        }
    }
    objects
}

/// Whether `operation` belongs to the move itself: a move, or a set of
/// `$movedFrom`.
fn is_move(operation: &Operation) -> bool {
    match operation.field.as_deref() {
        None => operation.op == MOVE,
        Some(field) => field == MOVED_FROM,
    }
}

/// `change` and every change its dependencies reach, among those held.
fn causal_past(
    change: ChangeId,
    dependencies: &BTreeMap<ChangeId, BTreeSet<ChangeId>>,
) -> BTreeSet<ChangeId> {
    let mut past = BTreeSet::from([change]);
    let mut next = vec![change];
    while let Some(id) = next.pop() {
        for dependency in dependencies.get(&id).into_iter().flatten() {
            if past.insert(*dependency) {
                next.push(*dependency);
            }
        }
    }
    past
}
