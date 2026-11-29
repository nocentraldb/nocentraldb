//! The view's fold of a rich-text operation (RFC 0013, "Folding" and
//! "Un-folding a rejected change"), with the compiler cfg `ncdb_rich_text`:
//! [`super::fold_field`] hands it the operation, and it folds it into the
//! field's state, read from `fs_<collection>` or kept by the view between
//! folds ([`super::kept`]).

use super::Error;
use super::fold::SqlFold;
use super::fold_field::load;
use super::model::{Field, FieldState};
use crate::change::Operation;
use crate::field_op::{Encoding, Origin};
use crate::log::OperationParkReason;
use crate::rich_text::{RichText, State};

/// What folding one rich-text operation did.
pub(super) struct Folded {
    /// The field's state after the operation.
    pub(super) state: State,
    /// Whether the operation folded, or why it parks.
    pub(super) result: Result<(), OperationParkReason>,
    /// Whether the field folds again in stamp order: the operation
    /// displaces operations or placeholders the state holds, or is earlier
    /// than one the state folded, holds or recorded as parked (RFC 0013,
    /// "Folding").
    pub(super) refold: bool,
    /// Whether the state changed and is written: an operation that parks
    /// on the field changes it too, since the state records the latest
    /// operation parked on it; one that does not decode leaves it.
    pub(super) changed: bool,
}

/// Folds a rich-text operation into `state`, or places it there as a
/// rejected change's (`placing`).
pub(super) fn rich_text(
    field_type: &RichText,
    mut state: State,
    operation: &Operation,
    origin: Origin,
    placing: bool,
) -> Folded {
    use crate::rich_text::Fit;
    let edit = match field_type.decode(operation, origin) {
        Ok(edit) => edit,
        Err(reason) => {
            return Folded {
                state,
                result: Err(reason),
                refold: false,
                changed: false,
            };
        }
    };
    let earlier = field_type.later_than(&state, &edit);
    if placing {
        let displaces = matches!(field_type.fit_placeholder(&state, &edit), Fit::Displaces(_));
        field_type.place(&mut state, &edit);
        return Folded {
            state,
            result: Ok(()),
            refold: displaces || earlier,
            changed: true,
        };
    }
    let displaces = matches!(field_type.fit(&state, &edit), Fit::Displaces(_));
    let result = field_type.try_apply(&mut state, &edit);
    if result.is_err() {
        field_type.note_parked(&mut state, &edit);
    }
    Folded {
        state,
        result,
        refold: displaces || earlier,
        changed: true,
    }
}

impl SqlFold<'_> {
    /// Folds a rich-text operation, or places it as a rejected change's,
    /// and writes the field's state. A receive's fold takes the state from
    /// the fields the view keeps and keeps it there, its bytes written when
    /// the transaction ends ([`super::kept`]); every other fold reads the
    /// state's bytes and writes them back.
    pub(super) fn fold_rich_text(
        &self,
        field_type: &RichText,
        origin: Origin,
        operation: &Operation,
    ) -> Result<Result<(), OperationParkReason>, Error> {
        let collection = &operation.collection;
        let name = operation.field.as_deref().expect("a field operation");
        let object = operation.object;
        // The trace of a moved object keeps no field: the operation is
        // decoded and folded, so that it parks as on every copy, but the
        // view keeps nothing of it (RFC 0016). Whether it parks depends on
        // the field's state, so a refold in stamp order decides it,
        // keeping the state while it runs.
        let trace = self.flags(object)?.moved && self.refolding != Some((object, name.to_owned()));
        let kept = self.kept.filter(|_| !trace);
        let key = (self.space, collection.clone(), object, name.to_owned());
        let taken = kept.and_then(|kept| kept.borrow_mut().take(&key));
        let (state, unwritten) = match taken {
            Some(taken) => taken,
            None => match load(
                &self.statements,
                self.prefix,
                self.space,
                collection,
                name,
                object,
                &Field::RichText(*field_type),
            )? {
                FieldState::RichText(state) => (state, false),
                _ => unreachable!("a rich-text field's state is rich text"),
            },
        };
        // Whether the table holds a row for the field: a kept field
        // always has one, so that the rows the fold counts stay as they
        // are; a state nobody wrote may have none.
        let stored = unwritten || state != State::default();
        let folded = rich_text(field_type, state, operation, origin, self.placing);
        self.displaces.set(folded.refold || trace);
        if trace {
            return Ok(folded.result);
        }
        let Some(kept) = kept else {
            if folded.changed {
                let bytes = folded.state.bytes();
                self.write(collection, name, object, bytes, None)?;
            }
            return Ok(folded.result);
        };
        let unwritten = match (folded.changed, stored) {
            (false, _) => unwritten,
            (true, true) => {
                self.row(collection, object)?;
                true
            }
            (true, false) => {
                self.write(collection, name, object, folded.state.bytes(), None)?;
                false
            }
        };
        let evicted = kept.borrow_mut().put(key, folded.state, unwritten);
        if let Some((field, state)) = evicted {
            super::kept::write(self.conn, &field, &state)?;
            self.statements.count_state_write();
        }
        Ok(folded.result)
    }
}

/// Whether `placeholder`, an operation of a rejected change, gives way to
/// one of `operations` in its field: only a rich-text field keeps
/// placeholders.
pub(super) fn field_gives_way(
    model: &super::model::Model,
    placeholder: (Origin, &Operation),
    operations: &[(Origin, Operation)],
) -> bool {
    let operation = placeholder.1;
    let name = operation.field.as_deref().unwrap_or("");
    match model.field(&operation.collection, name) {
        Some(super::model::Field::RichText(t)) => gives_way(t, placeholder, operations),
        _ => false,
    }
}

/// Whether the rich-text operation `placeholder`, of a rejected change,
/// gives way to one of `operations`, the field's other operations, because
/// one adds one of its ids: then the refold does not place it.
pub(super) fn gives_way(
    field_type: &crate::rich_text::RichText,
    placeholder: (Origin, &Operation),
    operations: &[(Origin, Operation)],
) -> bool {
    let Ok(placeholder) = field_type.decode(placeholder.1, placeholder.0) else {
        return false;
    };
    let edits: Vec<_> = operations
        .iter()
        .filter_map(|(origin, operation)| field_type.decode(operation, *origin).ok())
        .collect();
    field_type.gives_way(&placeholder, &edits)
}
