//! A field operation's fold into the view's tables (RFC 0006, "One
//! change", step 3): [`SqlFold::fold_field`] loads the field's merge state
//! from `fs_<collection>`, applies the operation through its field type,
//! and writes the state back and the read value into the field's column of
//! `c_<collection>`.

use rusqlite::params;
use rusqlite::types::Value as Sql;

use super::Error;
use super::columns::{column_value, personal_column, reference_column};
use super::fold::SqlFold;
use super::fold_statements::Statements;
use super::model::{Field, FieldState};
use super::plugin;
use super::schema::{column, states_in};
use super::state;
use crate::change::Operation;
use crate::field_op::{Encoding, Origin};
use crate::ids::{ObjectId, SpaceId};
use crate::log::OperationParkReason;
use crate::personal::Place;

impl SqlFold<'_> {
    /// Folds a field operation the model knows, or says why it parks.
    pub(super) fn fold_field(
        &self,
        origin: Origin,
        operation: &Operation,
    ) -> Result<Result<(), OperationParkReason>, Error> {
        let collection = &operation.collection;
        let name = operation.field.as_deref().expect("a field operation");
        let field = self.model.field(collection, name).expect("a known field");
        let state = load(
            &self.statements,
            self.prefix,
            self.space,
            collection,
            name,
            operation.object,
            field,
        )?;
        let personal = self.model.person(collection, name).is_some();
        // A rich-text operation that parks still changes the field's
        // state: it records the latest operation parked on it.
        #[cfg_attr(not(ncdb_rich_text), allow(unused_mut))]
        let mut parked_state: Option<Vec<u8>> = None;
        let folded = match (field, state) {
            (Field::Basic(t), FieldState::Basic(s)) if personal => apply(t, s, operation, origin)
                .map(|(bytes, read)| {
                    let place = Place {
                        space: self.space,
                        object: operation.object,
                        person_key: [0; 16],
                        collection,
                        field: name,
                    };
                    (
                        bytes,
                        Some(personal_column(t, place, read.value, self.keys)),
                    )
                }),
            (Field::Basic(t), FieldState::Basic(s)) => apply(t, s, operation, origin)
                .map(|(bytes, read)| (bytes, Some(column_value(read.value)))),
            (Field::Link(t), FieldState::Basic(s)) => apply(t, s, operation, origin)
                .map(|(bytes, read)| (bytes, Some(column_value(read.value)))),
            (Field::Ref(t), FieldState::Basic(s)) => apply(t, s, operation, origin)
                .map(|(bytes, read)| (bytes, Some(reference_column(read.value)))),
            (Field::Person(t), FieldState::Basic(s)) => {
                apply(t, s, operation, origin).map(|(bytes, _)| (bytes, None))
            }
            (Field::Set(t), FieldState::Set(s)) => {
                apply(t, s, operation, origin).map(|(bytes, _)| (bytes, None))
            }
            (Field::Links(t), FieldState::Set(s)) => {
                apply(t, s, operation, origin).map(|(bytes, _)| (bytes, None))
            }
            (Field::Plugin(t), FieldState::Plugin(s)) => {
                plugin::apply(t, &s, operation, origin)?.map(|bytes| (bytes, None))
            }
            #[cfg(ncdb_rich_text)]
            (Field::RichText(t), FieldState::RichText(s)) => {
                let folded =
                    super::rich_text_fold::rich_text(t, s, operation, origin, self.placing);
                self.displaces.set(folded.refold);
                parked_state = folded.parked;
                folded.result.map(|bytes| (bytes, None))
            }
            _ => unreachable!("a field's state matches its type"),
        };
        // The trace of a moved object keeps no field: the operation is
        // decoded and folded, so that it parks as on every copy, but the
        // view keeps nothing of it (RFC 0016). Whether a rich-text
        // operation parks depends on the field's state, so a refold in
        // stamp order decides it, keeping the state while it runs.
        let trace = self.flags(operation.object)?.moved
            && self.refolding != Some((operation.object, name.to_owned()));
        #[cfg(ncdb_rich_text)]
        if trace && matches!(field, Field::RichText(_)) {
            self.displaces.set(true);
        }
        Ok(match folded {
            Ok(_) if trace => Ok(()),
            Ok((bytes, read)) => {
                self.write(collection, name, operation.object, bytes, read)?;
                Ok(())
            }
            Err(reason) => {
                if let Some(bytes) = parked_state.filter(|_| !trace) {
                    self.write(collection, name, operation.object, bytes, None)?;
                }
                Err(reason)
            }
        })
    }

    /// Writes a field's new state and its read value.
    fn write(
        &self,
        collection: &str,
        field: &str,
        object: ObjectId,
        bytes: Vec<u8>,
        read: Option<Sql>,
    ) -> Result<(), Error> {
        self.statements.execute(
            &format!(
                "INSERT INTO {} (space_id, object_id, field, state) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT DO UPDATE SET state = excluded.state",
                self.states(collection)
            ),
            params![self.space.0, object.0, field, bytes],
        )?;
        self.statements.count_state_write();
        self.row(collection, object)?;
        if let Some(read) = read {
            self.statements.execute(
                &format!(
                    "UPDATE {} SET {} = ?3 WHERE space_id = ?1 AND object_id = ?2",
                    self.rows(collection),
                    column(field)
                ),
                params![self.space.0, object.0, read],
            )?;
        }
        Ok(())
    }
}

/// The merge state of a field, empty when nobody wrote it.
pub(super) fn load(
    statements: &Statements<'_>,
    prefix: &str,
    space: SpaceId,
    collection: &str,
    field_name: &str,
    object: ObjectId,
    field: &Field,
) -> Result<FieldState, Error> {
    let bytes: Option<Vec<u8>> = statements.query_row(
        &format!(
            "SELECT state FROM {} WHERE space_id = ?1 AND object_id = ?2 AND field = ?3",
            states_in(prefix, collection)
        ),
        params![space.0, object.0, field_name],
        |r| r.get(0),
    )?;
    if bytes.is_some() {
        statements.count_state_read();
    }
    Ok(match (bytes, field.empty()) {
        (None, empty) => empty,
        (Some(bytes), FieldState::Basic(_)) => FieldState::Basic(state::basic(&bytes)?),
        (Some(bytes), FieldState::Set(_)) => FieldState::Set(state::set(&bytes)?),
        (Some(bytes), FieldState::Plugin(_)) => FieldState::Plugin(bytes),
        #[cfg(ncdb_rich_text)]
        (Some(bytes), FieldState::RichText(_)) => FieldState::RichText(state::rich_text(&bytes)?),
    })
}

/// Decodes `operation` with its field type, applies it to `state`, and
/// returns the new state's bytes and read value.
fn apply<T: Encoding>(
    field_type: &T,
    mut state: T::State,
    operation: &Operation,
    origin: Origin,
) -> Result<(Vec<u8>, T::Read), OperationParkReason> {
    let op = field_type.decode(operation, origin)?;
    field_type.apply(&mut state, &op);
    Ok((field_type.state_bytes(&state), field_type.read(&state)))
}
