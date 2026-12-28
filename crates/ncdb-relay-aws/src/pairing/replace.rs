//! A member's new request in place of its open request (RFC 0019, "What
//! the relay checks"; owner, 2026-12-28, NOC-1049). The opening
//! transaction then puts the member's item on the condition that it still
//! names the open request, deletes the open request's item on the
//! condition that it is open and has not lapsed, deletes its id item, and
//! takes it out of its mailbox: through the new request's mailbox put when
//! both are under one identity, or with an update of the other mailbox. A
//! wait neither replaces nor is replaced.

use aws_sdk_dynamodb::types::{Delete, Put, TransactWriteItem};
use ncdb_relay::store::StoreError;
use ncdb_relay::store::pairing::{NewPairing, Opened, Pairing, PairingState, Replaced, RequestId};

use super::{MEMBER, OPEN, built, delete_id, get, leave_mailbox, owner, pairing_key, stored};
use crate::Aws;
use crate::item::{b, get_id, get_n, n, ttl};
use crate::schema::attr;

/// What the member of a new request or wait holds open.
pub(super) enum Held {
    /// Nothing that has not lapsed.
    None,
    /// A wait, or a request while the new one is a wait: nothing is stored.
    Busy,
    /// A request that the new request takes the place of.
    Request(Pairing),
}

/// What the member of `new` holds open at `now`. A member's item whose
/// request is no longer open counts as busy, as before a replace existed.
pub(super) async fn held(aws: &Aws, new: &NewPairing, now: u64) -> Result<Held, StoreError> {
    let Some(item) = get(aws, &new.member.0, MEMBER).await? else {
        return Ok(Held::None);
    };
    if get_n(&item, super::TABLE, attr::UNTIL)? <= now {
        return Ok(Held::None);
    }
    if new.sealed.is_none() {
        return Ok(Held::Busy);
    }
    let id = RequestId(get_id(&item, super::TABLE, attr::ID)?);
    let Some(identity) = owner(aws, id).await? else {
        return Ok(Held::Busy);
    };
    Ok(match stored(aws, &identity, id).await? {
        Some(old)
            if !old.wait
                && old.member == new.member
                && old.state == PairingState::Open
                && old.until > now =>
        {
            Held::Request(old)
        }
        _ => Held::Busy,
    })
}

/// What opening `new` in place of `old` returns.
pub(super) fn replaced(old: &Pairing) -> Opened {
    Opened::Replaced(Replaced {
        id: old.id,
        identity: old.identity,
        wait: old.wait,
    })
}

/// The member's item naming `new`, on the condition that it still names
/// `old`.
pub(super) fn take_member(
    aws: &Aws,
    new: &NewPairing,
    old: &Pairing,
) -> Result<TransactWriteItem, StoreError> {
    let put = Put::builder()
        .table_name(&aws.names.pairing)
        .item(attr::IDENTITY, b(&new.member.0))
        .item(attr::ITEM, b(MEMBER))
        .item(attr::ID, b(&new.id.0))
        .item(attr::UNTIL, n(new.until))
        .item(attr::TTL, ttl(new.until))
        .condition_expression("#id = :old")
        .expression_attribute_names("#id", attr::ID)
        .expression_attribute_values(":old", b(&old.id.0))
        .build()
        .map_err(built)?;
    Ok(TransactWriteItem::builder().put(put).build())
}

/// The items that delete `old`, after the new request's own: its item, on
/// the condition that it is still open and has not lapsed, its id item,
/// and its place in its mailbox when that is not `identity`'s, whose put
/// already leaves it out.
pub(super) fn drop_old(
    aws: &Aws,
    old: &Pairing,
    identity: &[u8; 32],
    now: u64,
) -> Result<Vec<TransactWriteItem>, StoreError> {
    let delete = Delete::builder()
        .table_name(&aws.names.pairing)
        .key(attr::IDENTITY, b(&old.identity))
        .key(attr::ITEM, b(&pairing_key(old.id)))
        .condition_expression("#state = :open AND #until > :now")
        .expression_attribute_names("#state", attr::STATE)
        .expression_attribute_names("#until", attr::UNTIL)
        .expression_attribute_values(":open", n(OPEN))
        .expression_attribute_values(":now", n(now))
        .build()
        .map_err(built)?;
    let mut items = vec![
        TransactWriteItem::builder().delete(delete).build(),
        TransactWriteItem::builder()
            .delete(delete_id(aws, old.id)?)
            .build(),
    ];
    if old.identity != *identity {
        items.push(leave_mailbox(aws, old)?);
    }
    Ok(items)
}
