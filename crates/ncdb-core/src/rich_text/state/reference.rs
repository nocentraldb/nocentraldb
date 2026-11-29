//! The state's canonical CBOR built as a [`Value`] and written with the
//! profile's general encoder, as the core wrote it before [`super::codec`]
//! (NOC-635): the tests hold the hand-written encoding to it, byte for
//! byte, and its reading to this one's.

use std::collections::BTreeMap;

use super::{Corrupt, Record, State};
use crate::cbor::{self, Key, Value};
use crate::clock::Hlc;
use crate::ids::{ChangeId, MemberId, OperationId};
use crate::rich_text::update::{Range, Run};

use super::{CLIENTS, DOCUMENT, EDITS, PARKED, PLACEHOLDERS};

pub(super) fn bytes(state: &State) -> Vec<u8> {
    let clients = state
        .clients
        .iter()
        .map(|(client, nonce)| (Key::Unsigned(*client), Value::Bytes(nonce.to_vec())))
        .collect();
    let mut map: BTreeMap<Key, Value> = [
        (
            Key::Unsigned(DOCUMENT),
            Value::Bytes(state.document.clone()),
        ),
        (Key::Unsigned(EDITS), records_value(&state.edits)),
        (Key::Unsigned(CLIENTS), Value::Map(clients)),
    ]
    .into();
    if !state.placeholders.is_empty() {
        map.insert(
            Key::Unsigned(PLACEHOLDERS),
            records_value(&state.placeholders),
        );
    }
    if let Some((stamp, author, id)) = state.parked {
        map.insert(
            Key::Unsigned(PARKED),
            Value::Array(vec![
                Value::Array(vec![
                    Value::Bytes(id.change.0.to_vec()),
                    Value::Unsigned(id.position),
                ]),
                Value::Bytes(author.0.to_vec()),
                Value::Unsigned(stamp.0),
            ]),
        );
    }
    cbor::encode(&Value::Map(map))
}

pub(super) fn from_bytes(bytes: &[u8]) -> Result<State, Corrupt> {
    let Value::Map(mut map) = cbor::decode(bytes).map_err(|_| Corrupt)? else {
        return Err(Corrupt);
    };
    let mut take = |key| map.remove(&Key::Unsigned(key)).ok_or(Corrupt);
    let (Value::Bytes(document), Value::Array(edits), Value::Map(clients)) =
        (take(DOCUMENT)?, take(EDITS)?, take(CLIENTS)?)
    else {
        return Err(Corrupt);
    };
    let placeholders = match map.remove(&Key::Unsigned(PLACEHOLDERS)) {
        None => Vec::new(),
        // Written only when the state holds one.
        Some(Value::Array(placeholders)) if !placeholders.is_empty() => placeholders,
        Some(_) => return Err(Corrupt),
    };
    let parked = match map.remove(&Key::Unsigned(PARKED)) {
        None => None,
        Some(value) => Some(parked(value)?),
    };
    if !map.is_empty() {
        return Err(Corrupt);
    }
    Ok(State {
        document,
        edits: edits.into_iter().map(record).collect::<Result<_, _>>()?,
        placeholders: placeholders
            .into_iter()
            .map(record)
            .collect::<Result<_, _>>()?,
        clients: clients
            .into_iter()
            .map(|entry| match entry {
                (Key::Unsigned(client), Value::Bytes(nonce)) => {
                    Ok((client, nonce.try_into().map_err(|_| Corrupt)?))
                }
                _ => Err(Corrupt),
            })
            .collect::<Result<_, _>>()?,
        parked,
        loaded: Default::default(),
    })
}

fn records_value(records: &BTreeMap<OperationId, Record>) -> Value {
    Value::Array(
        records
            .iter()
            .map(|(id, record)| {
                Value::Array(vec![
                    Value::Array(vec![
                        Value::Bytes(id.change.0.to_vec()),
                        Value::Unsigned(id.position),
                    ]),
                    Value::Bytes(record.author.0.to_vec()),
                    Value::Unsigned(record.stamp.0),
                    Value::Array(record.runs.iter().map(run_value).collect()),
                    Value::Array(record.deletes.iter().map(range_value).collect()),
                ])
            })
            .collect(),
    )
}

fn run_value(run: &Run) -> Value {
    let Value::Array(mut items) = range_value(&run.range) else {
        unreachable!("a range is an array")
    };
    items.push(Value::Bytes(run.digest.to_vec()));
    Value::Array(items)
}

fn range_value(range: &Range) -> Value {
    Value::Array(vec![
        Value::Unsigned(range.client),
        Value::Unsigned(range.clock),
        Value::Unsigned(range.len),
    ])
}

fn record(value: Value) -> Result<(OperationId, Record), Corrupt> {
    let Value::Array(items) = value else {
        return Err(Corrupt);
    };
    let [id, author, stamp, runs, deletes] = <[Value; 5]>::try_from(items).map_err(|_| Corrupt)?;
    let id = match id {
        Value::Array(pair) => match <[Value; 2]>::try_from(pair) {
            Ok([Value::Bytes(change), Value::Unsigned(position)]) => OperationId {
                change: ChangeId(change.try_into().map_err(|_| Corrupt)?),
                position,
            },
            _ => return Err(Corrupt),
        },
        _ => return Err(Corrupt),
    };
    let (Value::Bytes(author), Value::Unsigned(stamp), Value::Array(runs), Value::Array(deletes)) =
        (author, stamp, runs, deletes)
    else {
        return Err(Corrupt);
    };
    let runs = runs
        .into_iter()
        .map(|value| match value {
            Value::Array(mut items) if items.len() == 4 => {
                let Some(Value::Bytes(digest)) = items.pop() else {
                    return Err(Corrupt);
                };
                Ok(Run {
                    range: range(Value::Array(items))?,
                    digest: digest.try_into().map_err(|_| Corrupt)?,
                })
            }
            _ => Err(Corrupt),
        })
        .collect::<Result<_, _>>()?;
    Ok((
        id,
        Record {
            author: MemberId(author.try_into().map_err(|_| Corrupt)?),
            stamp: Hlc(stamp),
            runs,
            deletes: deletes.into_iter().map(range).collect::<Result<_, _>>()?,
        },
    ))
}

fn parked(value: Value) -> Result<(Hlc, MemberId, OperationId), Corrupt> {
    let Value::Array(items) = value else {
        return Err(Corrupt);
    };
    match <[Value; 3]>::try_from(items).map_err(|_| Corrupt)? {
        [
            Value::Array(id),
            Value::Bytes(author),
            Value::Unsigned(stamp),
        ] => {
            let id = match <[Value; 2]>::try_from(id).map_err(|_| Corrupt)? {
                [Value::Bytes(change), Value::Unsigned(position)] => OperationId {
                    change: ChangeId(change.try_into().map_err(|_| Corrupt)?),
                    position,
                },
                _ => return Err(Corrupt),
            };
            Ok((
                Hlc(stamp),
                MemberId(author.try_into().map_err(|_| Corrupt)?),
                id,
            ))
        }
        _ => Err(Corrupt),
    }
}

fn range(value: Value) -> Result<Range, Corrupt> {
    match value {
        Value::Array(items) => match <[Value; 3]>::try_from(items) {
            Ok(
                [
                    Value::Unsigned(client),
                    Value::Unsigned(clock),
                    Value::Unsigned(len),
                ],
            ) => Ok(Range { client, clock, len }),
            _ => Err(Corrupt),
        },
        _ => Err(Corrupt),
    }
}
