//! What the tests of the control-only index share (NOC-660): changes of
//! both kinds, the raw items of `log` and `spaces`, and ways to make an
//! item look as a relay before the index, or an index that lags, leaves it.

#![allow(dead_code)]

use std::collections::HashMap;

use aws_sdk_dynamodb::types::AttributeValue;
use ncdb_core::change::Kind;
use ncdb_core::ids::{ChangeId, MemberId, SpaceId};
use ncdb_relay::store::{Entry, NewEntry};
use ncdb_relay_aws::INDEX_ITEM;

use super::fresh::Aws;

pub type Item = HashMap<String, AttributeValue>;

pub fn space(n: u8) -> SpaceId {
    SpaceId([n; 16])
}

/// A change with id `n` of `kind`, whose frame names `n`.
pub fn entry(n: u32, kind: Kind) -> NewEntry {
    let mut change = [0xC2; 32];
    change[..4].copy_from_slice(&n.to_be_bytes());
    NewEntry {
        change: ChangeId(change),
        accepted_at: 1_700_000_000_000 + u64::from(n),
        author: MemberId([7; 32]),
        kind,
        frame: n.to_be_bytes().repeat(4),
    }
}

/// Changes `from..from + count`, where every change `n` with `n % 3 == 1`
/// is a control change: 1, 4, 7, 10, 13 and so on.
pub fn entries(from: u32, count: u32) -> Vec<NewEntry> {
    (from..from + count)
        .map(|n| match n % 3 {
            1 => entry(n, Kind::CONTROL),
            _ => entry(n, Kind::SEALED),
        })
        .collect()
}

fn b(bytes: &[u8]) -> AttributeValue {
    AttributeValue::B(bytes.to_vec().into())
}

fn n(number: u64) -> AttributeValue {
    AttributeValue::N(number.to_string())
}

fn log_key(space: SpaceId, position: u64) -> Item {
    HashMap::from([
        ("space".into(), b(&space.0)),
        ("position".into(), n(position)),
    ])
}

fn get(aws: &Aws, table: &str, key: Item) -> Option<Item> {
    aws.runtime
        .block_on(
            aws.db()
                .get_item()
                .table_name(table)
                .set_key(Some(key))
                .consistent_read(true)
                .send(),
        )
        .expect("the table answers")
        .item
}

/// The raw `log` item at `position` of `space`.
pub fn log_item(aws: &Aws, space: SpaceId, position: u64) -> Item {
    get(aws, &aws.names.log, log_key(space, position)).expect("a log item")
}

/// The raw head item of `space` in `spaces`.
pub fn head_item(aws: &Aws, space: SpaceId) -> Item {
    get(
        aws,
        &aws.names.spaces,
        HashMap::from([("space".into(), b(&space.0))]),
    )
    .expect("a head item")
}

/// A number attribute of `item`, if it has one.
pub fn number(item: &Item, name: &str) -> Option<u64> {
    match item.get(name) {
        Some(AttributeValue::N(text)) => Some(text.parse().expect("a number")),
        _ => None,
    }
}

fn update(aws: &Aws, table: &str, key: Item, expression: &str, values: Option<Item>) {
    aws.runtime
        .block_on(
            aws.db()
                .update_item()
                .table_name(table)
                .set_key(Some(key))
                .update_expression(expression)
                .set_expression_attribute_values(values)
                .send(),
        )
        .expect("the table takes the update");
}

/// Takes `control_position` off the `log` item at `position`, so that the
/// index no longer holds it, as an index that lags behind the log does
/// not hold it yet.
pub fn hide(aws: &Aws, space: SpaceId, position: u64) {
    let key = log_key(space, position);
    update(aws, &aws.names.log, key, "REMOVE control_position", None);
}

/// Makes the `log` item at `position` look as a relay before NOC-660
/// wrote it: without `control_position` and `control_number`.
pub fn unindex(aws: &Aws, space: SpaceId, position: u64) {
    let key = log_key(space, position);
    let remove = "REMOVE control_position, control_number";
    update(aws, &aws.names.log, key, remove, None);
}

/// Takes the control count off the head item of `space`, as a relay
/// before NOC-660 left it.
pub fn uncount(aws: &Aws, space: SpaceId) {
    let key = HashMap::from([("space".into(), b(&space.0))]);
    update(aws, &aws.names.spaces, key, "REMOVE controls", None);
}

/// Gives the `log` item at `position` an index entry with `number`,
/// whatever its kind.
pub fn index_as(aws: &Aws, space: SpaceId, position: u64, number: u64) {
    let values = HashMap::from([(":p".into(), n(position)), (":n".into(), n(number))]);
    let set = "SET control_position = :p, control_number = :n";
    update(
        aws,
        &aws.names.log,
        log_key(space, position),
        set,
        Some(values),
    );
}

/// Forgets that the backfill is done, as for tables made before NOC-660.
pub fn forget_done(aws: &Aws) {
    aws.runtime
        .block_on(
            aws.db()
                .delete_item()
                .table_name(&aws.names.spaces)
                .key("space", b(INDEX_ITEM))
                .send(),
        )
        .expect("the spaces table takes the delete");
}

pub fn positions(read: &[Entry]) -> Vec<u64> {
    read.iter().map(|entry| entry.position).collect()
}
