//! A move back (RFC 0016, "Moving back, and moving again"; NOC-562): a
//! move into a space that holds the object as the trace of an earlier move.
//! The create there takes the trace's move back, and its values are the
//! difference between what the object reads now and what that space read
//! of it when it moved: each basic value, link or reference written over
//! the writes the move saw, or cleared when it reads unset now, and each
//! set element added or removed. So the space reads the object as it is
//! now, with no conflict from values the mover had seen, and a later edit,
//! which the move did not see, stays a concurrent write there.

use std::collections::BTreeMap;

use ncdb_core::field::FieldType;
use ncdb_core::view::{Field, FieldState, Model, Row};

use crate::db::Inner;
use crate::error::{Error, storage};
use crate::object::{Object, value as read_value};
use crate::value::{Repr, Value};

/// The field states the copy of `space` held of `object`, which takes the
/// id `id` there, when it moved out of `space`, when `space` holds it as a
/// trace: the move into `space` is a move back. `None` for any other move.
/// `id` is the object's own id, or the id an edge's ends derive in `space`
/// (`crate::edge::moved_id`).
pub(crate) fn base(
    inner: &Inner,
    space: ncdb_core::ids::SpaceId,
    object: &Object,
    id: ncdb_core::ids::ObjectId,
) -> Result<Option<BTreeMap<String, FieldState>>, Error> {
    let held = Object::read(inner, space, object.collection(), id)?;
    if !held.is_some_and(|held| held.moved_to().is_some()) {
        return Ok(None);
    }
    let (Some(state), Some(log)) = (inner.spaces.get(&space), inner.view.log(space)) else {
        return Ok(Some(BTreeMap::new()));
    };
    let mut frames = inner.view.stored_frames();
    let fields =
        ncdb_core::moves::fields_before_move(log, &state.checks, &mut frames, &inner.model, id);
    frames.finish().map_err(storage)?;
    Ok(Some(fields))
}

/// The values a move back writes into the space whose state of the object
/// was `base`, for `carried`, the values it carries: each basic value, link
/// or reference that differs, or a clear of one `base` holds and `carried`
/// does not; the elements of each set or links of many to add and to
/// remove. Every other value stays as carried.
pub(crate) fn difference(
    model: &Model,
    collection: &str,
    base: &BTreeMap<String, FieldState>,
    carried: Vec<(String, Value)>,
    holder: crate::stored_file::Holder,
) -> Vec<(String, Value)> {
    let row = Row {
        object: Default::default(),
        fields: base.clone(),
    };
    let mut now: BTreeMap<String, Value> = BTreeMap::new();
    let mut values = Vec::new();
    for (name, value) in carried {
        match model.field(collection, &name) {
            Some(
                Field::Basic(_) | Field::Link(_) | Field::Ref(_) | Field::Set(_) | Field::Links(_),
            ) => {
                now.insert(name, value);
            }
            _ => values.push((name, value)),
        }
    }
    for (name, field) in &model.collections[collection] {
        let Some(state) = base.get(name) else {
            values.extend(now.remove(name).map(|value| (name.clone(), value)));
            continue;
        };
        let carried = now.remove(name);
        match field {
            Field::Basic(_) | Field::Link(_) | Field::Ref(_) => {
                let single = live(field, state) == 1;
                match carried {
                    Some(value)
                        if single
                            && read_value(field, &row, name, holder).as_ref() == Some(&value) => {}
                    Some(value) => values.push((name.clone(), value)),
                    None if live(field, state) > 0 => values.push((name.clone(), Value::clear())),
                    None => {}
                }
            }
            Field::Set(_) | Field::Links(_) => {
                let had = elements(read_value(field, &row, name, holder));
                let has = elements(carried);
                let removed: Vec<Value> =
                    had.iter().filter(|e| !has.contains(e)).cloned().collect();
                let added: Vec<Value> = has.iter().filter(|e| !had.contains(e)).cloned().collect();
                if !removed.is_empty() {
                    values.push((name.clone(), Value::remove(removed)));
                }
                if !added.is_empty() {
                    values.push((name.clone(), Value::add(added)));
                }
            }
            _ => values.extend(carried.map(|value| (name.clone(), value))),
        }
    }
    values
}

/// How many writes of a basic value, link or reference `state` holds live:
/// its winner and each conflict.
fn live(field: &Field, state: &FieldState) -> usize {
    let FieldState::Basic(state) = state else {
        return 0;
    };
    let read = match field {
        Field::Basic(t) => t.read(state),
        Field::Link(t) => t.read(state),
        Field::Ref(t) => t.read(state),
        _ => return 0,
    };
    usize::from(read.value.is_some()) + read.conflicts.len()
}

/// The elements of a set's read value, or of the add a move carries.
fn elements(value: Option<Value>) -> Vec<Value> {
    match value.map(|value| value.0) {
        Some(Repr::List(elements) | Repr::Add(elements)) => elements,
        _ => Vec::new(),
    }
}
