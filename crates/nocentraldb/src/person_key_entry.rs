//! The person-key entry a write folds before content it seals under a
//! person key it drew (`crate::space`; RFC 0003, "The person key").

use ncdb_core::membership::{self, ControlBody, Entry};
use ncdb_core::view::View;

use crate::db::SpaceState;
use crate::error::{Error, storage};
use crate::next;
use crate::space::fold;

/// Writes the person-key entry of the person `drawn`, under the space's
/// current generation, folds it, and holds the key, which the view opens
/// with from then on. The device keeps its record and syncing puts it at
/// the relay's person-key store, with the write it is part of: when that
/// write is not committed, neither is kept (RFC 0003, "The person key";
/// RFC 0007, "Keys and the person-key store"; NOC-813, NOC-1080).
pub(crate) fn write(
    view: &mut View,
    state: &mut SpaceState,
    sync: Option<&mut crate::sync::SyncState>,
    space: ncdb_core::ids::SpaceId,
    member: &ncdb_core::keys::MemberKey,
    drawn: crate::personal::Drawn,
) -> Result<(), Error> {
    let id = drawn.person.person_key;
    let next = next::next(view, space, &state.checks, member.id());
    let generation = next.generation.expect("a writable space has a generation");
    let space_key = state
        .checks
        .space_key(generation)
        .expect("a writable space's key is held");
    let wrapped = membership::wrap_person_key(space_key, space, generation, id, &drawn.key);
    let signature = membership::sign_record(member, space, id, generation, &wrapped);
    let entry = Entry::PersonKey(membership::PersonKeyEntry {
        person_key: id,
        commitment: drawn.key.commitment(space, id),
        generation,
        record_hash: membership::record_hash(&wrapped),
    });
    let change = membership::write(
        member,
        space,
        next.sequence,
        generation,
        &ControlBody::new(crate::members::control_heads(view, space), entry),
    );
    fold(view, &mut state.checks, &change)?;
    // Nothing is sealed under the new key yet, so the view takes it
    // without opening every personal field of the space again (NOC-424),
    // and the content of this write opens with it as it folds.
    view.add_person_key(space, id, drawn.key.clone())
        .map_err(storage)?;
    state.opened.insert(id);
    state.person_keys.insert(id, drawn.key);
    let record = crate::sync::Record {
        person_key: id,
        generation,
        writer: member.id().0,
        wrapped: wrapped.to_vec(),
        signature,
    };
    crate::sync::put_person_key(view, state, sync, space, record);
    Ok(())
}
