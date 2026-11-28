//! The view's fold of a rich-text operation (RFC 0013, "Folding" and
//! "Un-folding a rejected change"), with the compiler cfg `ncdb_rich_text`:
//! [`super::fold`] hands it the field's state and keeps the bytes it
//! returns.

use crate::change::Operation;
use crate::field_op::{Encoding, Origin};
use crate::log::OperationParkReason;

/// What folding one rich-text operation did.
pub(super) struct Folded {
    /// The new state's bytes, or why the operation parks.
    pub(super) result: Result<Vec<u8>, OperationParkReason>,
    /// Whether the field folds again in stamp order: the operation
    /// displaces operations or placeholders the state holds, or is earlier
    /// than one the state folded, holds or recorded as parked (RFC 0013,
    /// "Folding").
    pub(super) refold: bool,
    /// The state's bytes when the operation parked on it: the state
    /// records the latest operation parked on the field.
    pub(super) parked: Option<Vec<u8>>,
}

/// Folds a rich-text operation into `state`, or places it there as a
/// rejected change's (`placing`).
pub(super) fn rich_text(
    field_type: &crate::rich_text::RichText,
    mut state: crate::rich_text::State,
    operation: &Operation,
    origin: Origin,
    placing: bool,
) -> Folded {
    use crate::field::FieldType;
    use crate::rich_text::Fit;
    let edit = match field_type.decode(operation, origin) {
        Ok(edit) => edit,
        Err(reason) => {
            return Folded {
                result: Err(reason),
                refold: false,
                parked: None,
            };
        }
    };
    let earlier = field_type.later_than(&state, &edit);
    if placing {
        let displaces = matches!(field_type.fit_placeholder(&state, &edit), Fit::Displaces(_));
        field_type.place(&mut state, &edit);
        return Folded {
            result: Ok(field_type.state_bytes(&state)),
            refold: displaces || earlier,
            parked: None,
        };
    }
    let displaces = matches!(field_type.fit(&state, &edit), Fit::Displaces(_));
    match field_type.try_apply(&mut state, &edit) {
        Ok(()) => Folded {
            result: Ok(field_type.state_bytes(&state)),
            refold: displaces || earlier,
            parked: None,
        },
        Err(reason) => {
            field_type.note_parked(&mut state, &edit);
            Folded {
                result: Err(reason),
                refold: displaces || earlier,
                parked: Some(field_type.state_bytes(&state)),
            }
        }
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
