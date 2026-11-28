//! A member of another account than the space's creating account (RFC
//! 0013, "A member of another account"): until a dependency update, the
//! fold parks that member's rich-text updates on every copy, its own
//! included, so the SDK refuses them before they are written, with
//! `RichTextOtherAccount`. The member's certificate in the space is
//! compared with the genesis's by the fold's rule
//! ([`ncdb_core::membership::Resolved::writes_as_other_account`]), so a
//! linked per-database account, whose certificate names its old account
//! key and no statement of the recovery key, counts as another account.
//!
//! Built only with the compiler cfg `ncdb_rich_text` (NOC-468).

use ncdb_core::change::Operation;
use ncdb_core::ids::{ObjectId as CoreObjectId, SpaceId as CoreSpaceId};
use ncdb_core::view::Field;

use crate::db::Inner;
use crate::error::{Error, ErrorCode};

/// Operation 5, the rich-text update.
const UPDATE: u64 = 5;

/// Whether this member writes in `space` as another account than the
/// space's creating account; false for a space the member does not hold,
/// which the write's own checks refuse.
pub(crate) fn other_account(inner: &Inner, space: CoreSpaceId) -> bool {
    let member = inner.member.key().id();
    inner.spaces.get(&space).is_some_and(|state| {
        state.checks.resolved().genesis().is_some()
            && state.checks.resolved().writes_as_other_account(member)
    })
}

/// Refuses `operations`, a change this member writes into `space`, when
/// one is a rich-text update and the member writes there as another
/// account.
pub(crate) fn refuse_writes(
    inner: &Inner,
    space: CoreSpaceId,
    operations: &[Operation],
) -> Result<(), Error> {
    let rich_text = operations.iter().find(|operation| {
        operation.op == UPDATE
            && operation.field.as_deref().is_some_and(|field| {
                matches!(
                    inner.model.field(&operation.collection, field),
                    Some(Field::RichText(_))
                )
            })
    });
    match rich_text {
        Some(operation) if other_account(inner, space) => Err(Error::new(
            ErrorCode::RichTextOtherAccount,
            crate::texts::error::rich_text_other_account(
                operation.field.as_deref().unwrap_or_default(),
                &operation.collection,
            ),
        )),
        _ => Ok(()),
    }
}

/// Refuses re-creating the document of `field` of `object` in `space`, for
/// a move or an ad-hoc copy, when the member writes there as another
/// account (Carsten, 2026-11-28, NOC-608, point 4).
pub(crate) fn refuse_re_create(
    inner: &Inner,
    space: CoreSpaceId,
    object: CoreObjectId,
    field: &str,
) -> Result<(), Error> {
    match other_account(inner, space) {
        true => Err(Error::new(
            ErrorCode::RichTextOtherAccount,
            crate::texts::error::move_rich_text_other_account(crate::id::ObjectId(object), field),
        )),
        false => Ok(()),
    }
}
