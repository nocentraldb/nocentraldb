//! An append, as RFC 0007 draws it ("Tables and keys"): one
//! `TransactWriteItems` of 2n + 1 items plus effects. The first item updates
//! the head in `spaces` on the condition that it is still the expected one;
//! each change puts its `log` item and its `changes` item, each on the
//! condition that no item has its key. A frame above
//! [`INLINE_LIMIT`](crate::INLINE_LIMIT) is written to S3 before the
//! transaction, so a `log` item never points to a missing object; the
//! orphan a failed transaction leaves goes with
//! [`sweep_orphans`](crate::AwsStore::sweep_orphans).
//!
//! A transaction a condition cancelled tells which one: the head's means
//! another append got there first, a `changes` item's that its change is a
//! duplicate. A transaction a conflict cancelled, another transaction on
//! the same items at the same moment, is sent again after a pause.

use std::collections::HashSet;

use aws_sdk_dynamodb::operation::transact_write_items::TransactWriteItemsError;
use aws_sdk_dynamodb::types::{Put, TransactWriteItem, Update};
use aws_sdk_s3::primitives::ByteStream;
use ncdb_core::change::Kind;
use ncdb_core::ids::{ChangeId, SpaceId};
use ncdb_relay::store::{AppendOutcome, Effect, MemberRecord, NewEntry, Position, StoreError};

use crate::admission;
use crate::controls::{self, Count};
use crate::item::{self, ATTEMPTS, b, failed, get_n, n};
use crate::schema::attr;
use crate::{Aws, INLINE_LIMIT, frame_key, statement};

/// The most items DynamoDB takes in one transaction.
pub const TRANSACTION_ITEMS: usize = 100;

/// The head of a space, read consistently: none if the relay holds no such
/// space.
pub async fn head(aws: &Aws, space: SpaceId) -> Result<Option<Position>, StoreError> {
    let out = aws
        .db
        .get_item()
        .table_name(&aws.names.spaces)
        .key(attr::SPACE, b(&space.0))
        .consistent_read(true)
        .send()
        .await
        .map_err(failed("read a head"))?;
    match out.item {
        Some(item) => Ok(Some(get_n(&item, "spaces", attr::HEAD)?)),
        None => Ok(None),
    }
}

/// The position of a change in a space's log, read consistently.
pub async fn find(
    aws: &Aws,
    space: SpaceId,
    change: ChangeId,
) -> Result<Option<Position>, StoreError> {
    let out = aws
        .db
        .get_item()
        .table_name(&aws.names.changes)
        .key(attr::SPACE, b(&space.0))
        .key(attr::CHANGE, b(&change.0))
        .consistent_read(true)
        .send()
        .await
        .map_err(failed("find a change"))?;
    match out.item {
        Some(item) => Ok(Some(get_n(&item, "changes", attr::POSITION)?)),
        None => Ok(None),
    }
}

/// What an append's effects write, each item once, as one transaction
/// writes an item once.
struct Writes {
    /// The member rows, the last row of each member only: the effects
    /// apply in order.
    rows: Vec<MemberRecord>,
    /// The account whose one space this is, when the relay does not list
    /// it.
    guest: Option<[u8; 32]>,
    /// The statement numbers to raise, the highest of each identity only.
    statements: Vec<([u8; 32], u64)>,
    /// The identity whose admission's count the append raises.
    admitted: Option<[u8; 32]>,
}

fn writes(effects: Vec<Effect>) -> Writes {
    let mut rows: Vec<MemberRecord> = Vec::new();
    let mut guest = None;
    let mut statements: Vec<([u8; 32], u64)> = Vec::new();
    let mut admitted = None;
    for effect in effects {
        match effect {
            Effect::Member(record) => {
                rows.retain(|row: &MemberRecord| row.member != record.member);
                rows.push(record);
            }
            Effect::GuestSpace(account) => guest = Some(account),
            Effect::AdmittedSpace(identity) => admitted = Some(identity),
            Effect::Statement { identity, number } => {
                match statements.iter_mut().find(|(held, _)| *held == identity) {
                    Some((_, held)) => *held = (*held).max(number),
                    None => statements.push((identity, number)),
                }
            }
        }
    }
    Writes {
        rows,
        guest,
        statements,
        admitted,
    }
}

pub async fn append(
    aws: &Aws,
    space: SpaceId,
    expected_head: Position,
    entries: Vec<NewEntry>,
    effects: Vec<Effect>,
) -> Result<AppendOutcome, StoreError> {
    let Writes {
        rows,
        guest,
        statements,
        admitted,
    } = writes(effects);
    let effect_items = rows.len()
        + usize::from(guest.is_some())
        + usize::from(admitted.is_some())
        + statements.len();
    if 2 * entries.len() + 1 + effect_items > TRANSACTION_ITEMS {
        return Err(StoreError(format!(
            "an append of {} changes and {} member rows is more than one transaction holds",
            entries.len(),
            rows.len()
        )));
    }
    let mut changes = HashSet::new();
    if !entries.iter().all(|entry| changes.insert(entry.change)) {
        return Err(StoreError("an append names one change twice".into()));
    }
    for entry in entries.iter().filter(|e| e.frame.len() > INLINE_LIMIT) {
        aws.s3
            .put_object()
            .bucket(&aws.names.bucket)
            .key(frame_key(space, entry.change))
            .body(ByteStream::from(entry.frame.clone()))
            .send()
            .await
            .map_err(failed("write a frame to S3"))?;
    }
    // The space's control count, read with its head, so that the numbers
    // this append gives follow on it (NOC-833 Q1). The count is part of the
    // head item's condition, so an append that another one overtakes is
    // retried with the count as it then stands.
    let mut count = controls::count(aws, space, expected_head).await?;
    let mut items = transaction(aws, space, expected_head, &entries, &rows, count)?;
    // The account's one space, when the relay does not list it: an item
    // in `spaces` under the account's identity, on the condition that none is
    // there (RFC 0007, "Who may create a space").
    let guest_at = items.len();
    if let Some(account) = guest {
        items.push(guest_item(aws, space, account)?);
    }
    // The admission's count it raises, on the condition that it stays
    // within the admission's spaces (RFC 0015, "How the relay takes it").
    let admitted_at = items.len();
    if let Some(identity) = admitted {
        items.push(admission::count(aws, identity)?);
    }
    // The statement numbers it raises (RFC 0015, "The account's identity").
    // They come last, so dropping one leaves the other positions as they are.
    let statements_at = items.len();
    for (identity, number) in statements {
        items.push(statement::raise(aws, identity, number)?);
    }
    let new_head = expected_head + entries.len() as u64;
    for attempt in 1..=ATTEMPTS {
        let result = aws
            .db
            .transact_write_items()
            .set_transact_items(Some(items.clone()))
            .send()
            .await;
        let error = match result {
            Ok(_) => return Ok(AppendOutcome::Appended { head: new_head }),
            Err(error) => error,
        };
        let codes: Vec<String> = match error.as_service_error() {
            Some(TransactWriteItemsError::TransactionCanceledException(cancelled)) => cancelled
                .cancellation_reasons()
                .iter()
                .map(|reason| reason.code().unwrap_or("None").to_owned())
                .collect(),
            Some(TransactWriteItemsError::TransactionInProgressException(_))
            | Some(TransactWriteItemsError::ProvisionedThroughputExceededException(_))
            | Some(TransactWriteItemsError::ThrottlingException(_)) => {
                item::back_off(attempt).await;
                continue;
            }
            _ => return Err(failed("append")(error)),
        };
        if let Some(outcome) = refused(aws, space, expected_head, &entries, &codes).await? {
            return Ok(outcome);
        }
        if guest.is_some()
            && codes
                .get(guest_at)
                .is_some_and(|code| code == "ConditionalCheckFailed")
        {
            return Ok(AppendOutcome::GuestSpaceTaken);
        }
        if admitted.is_some()
            && codes
                .get(admitted_at)
                .is_some_and(|code| code == "ConditionalCheckFailed")
        {
            return Ok(AppendOutcome::AdmissionSpent);
        }
        // An equal or higher number is stored: that update is not needed,
        // and the transaction goes again without it.
        let stored: Vec<usize> = (statements_at..items.len())
            .filter(|&i| codes.get(i).is_some_and(|c| c == "ConditionalCheckFailed"))
            .collect();
        if !stored.is_empty() {
            for i in stored.into_iter().rev() {
                items.remove(i);
            }
            continue;
        }
        // A condition that failed but whose head or change read back does
        // not show it is retried too: the read saw a later state.
        if !codes
            .iter()
            .all(|code| retried(code) || code == "ConditionalCheckFailed")
        {
            return Err(StoreError(format!("append: cancelled for {codes:?}")));
        }
        // The head's condition holds the control count, which the backfill
        // may have written meanwhile (NOC-833 Q1): the head item and the
        // control numbers of the `log` items go again with the count as it
        // now stands, and the items after them stay as they are.
        let now = controls::count(aws, space, expected_head).await?;
        if now != count {
            count = now;
            items[0] = head_update(aws, space, expected_head, &entries, count)?;
            for (i, log) in log_puts(aws, space, expected_head, &entries, count)?
                .into_iter()
                .enumerate()
            {
                items[1 + 2 * i] = log;
            }
        }
        item::back_off(attempt).await;
    }
    Err(StoreError("append: too many conflicts on the space".into()))
}

/// Whether a cancellation reason is one to send the transaction again for.
fn retried(code: &str) -> bool {
    matches!(
        code,
        "None" | "TransactionConflict" | "ThrottlingError" | "ProvisionedThroughputExceeded"
    )
}

/// What a transaction a condition cancelled means: the head moved, or a
/// change is held, at the position read back. None if no condition failed,
/// or the head or change read back does not show it, so the call tries
/// again.
async fn refused(
    aws: &Aws,
    space: SpaceId,
    expected_head: Position,
    entries: &[NewEntry],
    codes: &[String],
) -> Result<Option<AppendOutcome>, StoreError> {
    let failed_at = |i: usize| codes.get(i).is_some_and(|c| c == "ConditionalCheckFailed");
    if failed_at(0) {
        let actual = head(aws, space).await?.unwrap_or(0);
        if actual != expected_head {
            return Ok(Some(AppendOutcome::HeadMoved(actual)));
        }
        return Ok(None);
    }
    for (i, entry) in entries.iter().enumerate() {
        if failed_at(2 + 2 * i)
            && let Some(position) = find(aws, space, entry.change).await?
        {
            let change = entry.change;
            return Ok(Some(AppendOutcome::Duplicate { change, position }));
        }
    }
    Ok(None)
}

/// The item that records `space` as the one space of `account`, which the
/// relay does not list: in `spaces`, keyed by the account's 32-byte
/// identity, the recovery key or the account key of an account without
/// one (RFC 0015, "The account's identity"),
/// which no 16-byte space id and no 5-byte [`EPOCH_ITEM`](crate::EPOCH_ITEM)
/// can be, on the condition that the account has no such item yet.
fn guest_item(
    aws: &Aws,
    space: SpaceId,
    account: [u8; 32],
) -> Result<TransactWriteItem, StoreError> {
    let put = Put::builder()
        .table_name(&aws.names.spaces)
        .item(attr::SPACE, b(&account))
        .item(attr::GUEST_SPACE, b(&space.0))
        .condition_expression("attribute_not_exists(#space)")
        .expression_attribute_names("#space", attr::SPACE)
        .build()
        .map_err(|e| StoreError(format!("append: a transaction item: {e}")))?;
    Ok(TransactWriteItem::builder().put(put).build())
}

fn built(e: aws_sdk_dynamodb::error::BuildError) -> StoreError {
    StoreError(format!("append: a transaction item: {e}"))
}

/// The conditional update of the head of `space` from `expected_head` by
/// `entries`, and of its control count when they hold control changes
/// (NOC-833 Q1): the count `count` read before is the condition, so the
/// numbers the append gives follow on it, or, for a space the backfill has
/// not counted yet, the condition is that it still has no count, and the
/// append gives no numbers.
fn head_update(
    aws: &Aws,
    space: SpaceId,
    expected_head: Position,
    entries: &[NewEntry],
    count: Option<Count>,
) -> Result<TransactWriteItem, StoreError> {
    let new_head = expected_head + entries.len() as u64;
    let head = if expected_head == 0 {
        "(attribute_not_exists(#head) OR #head = :expected)"
    } else {
        "#head = :expected"
    };
    let controls = entries.iter().filter(|e| e.kind == Kind::CONTROL).count() as u64;
    let mut update = Update::builder()
        .table_name(&aws.names.spaces)
        .key(attr::SPACE, b(&space.0))
        .expression_attribute_names("#head", attr::HEAD)
        .expression_attribute_values(":expected", n(expected_head))
        .expression_attribute_values(":new", n(new_head));
    update = match count {
        None => update
            .update_expression("SET #head = :new")
            .condition_expression(head),
        Some(Count::Unnumbered) => update
            .update_expression("SET #head = :new")
            .condition_expression(format!("{head} AND attribute_not_exists(#controls)"))
            .expression_attribute_names("#controls", attr::CONTROLS),
        Some(Count::New) => update
            .update_expression("SET #head = :new, #controls = :count")
            .condition_expression(format!("{head} AND attribute_not_exists(#controls)"))
            .expression_attribute_names("#controls", attr::CONTROLS)
            .expression_attribute_values(":count", n(controls)),
        Some(Count::Counted(held)) => update
            .update_expression("SET #head = :new, #controls = :count")
            .condition_expression(format!("{head} AND #controls = :held"))
            .expression_attribute_names("#controls", attr::CONTROLS)
            .expression_attribute_values(":held", n(held))
            .expression_attribute_values(":count", n(held + controls)),
    };
    Ok(TransactWriteItem::builder()
        .update(update.build().map_err(built)?)
        .build())
}

/// The `log` item of each entry, in order, at the positions after
/// `expected_head`. A control item carries its position a second time, as
/// the sort key of the control-only index (NOC-660), and its control
/// number after the count `count` when the space has one (NOC-833 Q1); a
/// sealed item carries neither, so the index holds the control items
/// alone.
fn log_puts(
    aws: &Aws,
    space: SpaceId,
    expected_head: Position,
    entries: &[NewEntry],
    count: Option<Count>,
) -> Result<Vec<TransactWriteItem>, StoreError> {
    let mut number = match count {
        Some(Count::New) => Some(0),
        Some(Count::Counted(held)) => Some(held),
        Some(Count::Unnumbered) | None => None,
    };
    let mut puts = Vec::with_capacity(entries.len());
    for (i, entry) in entries.iter().enumerate() {
        let position = expected_head + 1 + i as u64;
        let mut log = Put::builder()
            .table_name(&aws.names.log)
            .item(attr::SPACE, b(&space.0))
            .item(attr::POSITION, n(position))
            .item(attr::CHANGE, b(&entry.change.0))
            .item(attr::ACCEPTED_AT, n(entry.accepted_at))
            .item(attr::AUTHOR, b(&entry.author.0))
            .item(attr::KIND, n(entry.kind.0))
            .item(attr::SIZE, n(entry.frame.len() as u64))
            .condition_expression("attribute_not_exists(#position)")
            .expression_attribute_names("#position", attr::POSITION);
        if entry.kind == Kind::CONTROL {
            log = log.item(attr::CONTROL_POSITION, n(position));
            if let Some(held) = number.as_mut() {
                *held += 1;
                log = log.item(attr::CONTROL_NUMBER, n(*held));
            }
        }
        log = if entry.frame.len() > INLINE_LIMIT {
            let key = frame_key(space, entry.change);
            log.item(
                attr::FRAME_KEY,
                aws_sdk_dynamodb::types::AttributeValue::S(key),
            )
        } else {
            log.item(attr::FRAME, b(&entry.frame))
        };
        puts.push(
            TransactWriteItem::builder()
                .put(log.build().map_err(built)?)
                .build(),
        );
    }
    Ok(puts)
}

/// The items of an append's transaction: the head, then the `log` and
/// `changes` item of each change in order, then the member rows.
fn transaction(
    aws: &Aws,
    space: SpaceId,
    expected_head: Position,
    entries: &[NewEntry],
    rows: &[MemberRecord],
    count: Option<Count>,
) -> Result<Vec<TransactWriteItem>, StoreError> {
    let names = &aws.names;
    let mut items = vec![head_update(aws, space, expected_head, entries, count)?];
    let logs = log_puts(aws, space, expected_head, entries, count)?;
    for (i, (entry, log)) in entries.iter().zip(logs).enumerate() {
        let position = expected_head + 1 + i as u64;
        let change = Put::builder()
            .table_name(&names.changes)
            .item(attr::SPACE, b(&space.0))
            .item(attr::CHANGE, b(&entry.change.0))
            .item(attr::POSITION, n(position))
            .condition_expression("attribute_not_exists(#change)")
            .expression_attribute_names("#change", attr::CHANGE);
        items.push(log);
        items.push(
            TransactWriteItem::builder()
                .put(change.build().map_err(built)?)
                .build(),
        );
    }
    for row in rows {
        let member = Put::builder()
            .table_name(&names.members)
            .item(attr::SPACE, b(&space.0))
            .item(attr::MEMBER, b(&row.member.0))
            .item(
                attr::CURRENT,
                aws_sdk_dynamodb::types::AttributeValue::Bool(row.current),
            )
            .item(attr::STATE, b(&row.state))
            .build()
            .map_err(built)?;
        items.push(TransactWriteItem::builder().put(member).build());
    }
    Ok(items)
}

/// Deletes the objects under `frames/` last modified before `cutoff` that
/// no `changes` item holds, and returns how many: one whole pass, with no
/// budget and no cursor. The Lambda runs [`crate::sweep::run`] instead,
/// which resumes across runs (NOC-293).
pub async fn sweep_orphans(aws: &Aws, cutoff: u64) -> Result<u32, StoreError> {
    let mut deleted = 0;
    let mut pages = aws
        .s3
        .list_objects_v2()
        .bucket(&aws.names.bucket)
        .prefix("frames/")
        .into_paginator()
        .send();
    while let Some(page) = pages.next().await {
        let page = page.map_err(failed("list frames in S3"))?;
        for object in page.contents() {
            if visit(aws, object, cutoff).await? {
                deleted += 1;
            }
        }
    }
    Ok(deleted)
}

/// Deletes `object` if it is under `frames/`, was last modified before
/// `cutoff` and no `changes` item holds it; whether it deleted it.
pub(crate) async fn visit(
    aws: &Aws,
    object: &aws_sdk_s3::types::Object,
    cutoff: u64,
) -> Result<bool, StoreError> {
    let (Some(key), Some(modified)) = (object.key(), object.last_modified()) else {
        return Ok(false);
    };
    let old = modified.to_millis().is_ok_and(|ms| ms < cutoff as i64);
    let Some((space, change)) = parse_frame_key(key) else {
        return Ok(false);
    };
    if !old || find(aws, space, change).await?.is_some() {
        return Ok(false);
    }
    aws.s3
        .delete_object()
        .bucket(&aws.names.bucket)
        .key(key)
        .send()
        .await
        .map_err(failed("delete an orphan frame"))?;
    Ok(true)
}

/// The space and change of a key [`frame_key`] wrote.
fn parse_frame_key(key: &str) -> Option<(SpaceId, ChangeId)> {
    let (space, change) = key.strip_prefix("frames/")?.split_once('/')?;
    let space = SpaceId(item::unhex(space)?.try_into().ok()?);
    let change = ChangeId(item::unhex(change)?.try_into().ok()?);
    Some((space, change))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ncdb_core::ids::MemberId;

    fn member(n: u8) -> MemberId {
        MemberId([n; 32])
    }

    #[test]
    fn a_frame_key_parses_back() {
        let (space, change) = (SpaceId([0xAB; 16]), ChangeId([0x01; 32]));
        assert_eq!(
            parse_frame_key(&frame_key(space, change)),
            Some((space, change))
        );
        assert_eq!(parse_frame_key("frames/zz/01"), None);
        assert_eq!(parse_frame_key("uploads/ab"), None);
    }

    #[test]
    fn the_last_row_of_a_member_wins() {
        let row = |m: u8, state: u8| MemberRecord {
            member: member(m),
            current: true,
            state: vec![state],
        };
        let effects = vec![
            Effect::Member(row(1, 1)),
            Effect::Member(row(2, 2)),
            Effect::Member(row(1, 3)),
        ];
        assert_eq!(writes(effects).rows, [row(2, 2), row(1, 3)]);
    }
}
