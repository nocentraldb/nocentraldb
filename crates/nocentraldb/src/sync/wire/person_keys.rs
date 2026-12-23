//! `person-keys` and `put-person-keys` as the member writes and reads
//! them (RFC 0007, "Keys and the person-key store"): the records, and the
//! cursor of a page ("Pages of person-key records"; NOC-1025).

use ncdb_core::cbor::{Key, Value};
use ncdb_core::ids::SpaceId;

use super::{Unreadable, bytes, field, fixed, map, message, uint};

/// A person-key record (RFC 0007, `record`): `{1: person-key id, 2:
/// generation, 3: writer member id, 4: wrapped, 5: signature}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    pub(crate) person_key: [u8; 16],
    pub(crate) generation: u64,
    pub(crate) writer: [u8; 32],
    pub(crate) wrapped: Vec<u8>,
    pub(crate) signature: [u8; 64],
}

impl Record {
    fn value(&self) -> Value {
        let fields = [
            Value::Bytes(self.person_key.to_vec()),
            Value::Unsigned(self.generation),
            Value::Bytes(self.writer.to_vec()),
            Value::Bytes(self.wrapped.clone()),
            Value::Bytes(self.signature.to_vec()),
        ];
        Value::Map((1..).map(Key::Unsigned).zip(fields).collect())
    }
}

/// `person-keys {req, space, after}`: one page of the space's person-key
/// records, after the person-key id `after` or, without it, the first
/// (RFC 0007, "Pages of person-key records"). An older relay refuses
/// `after`, and never sends the `next` that asks for it.
pub(crate) fn person_keys(req: u64, space: SpaceId, after: Option<[u8; 16]>) -> Vec<u8> {
    let mut fields = vec![Value::Bytes(space.0.to_vec())];
    if let Some(after) = after {
        fields.push(Value::Bytes(after.to_vec()));
    }
    message("person-keys", Some(req), fields)
}

pub(crate) fn put_person_keys(req: u64, space: SpaceId, records: &[Record]) -> Vec<u8> {
    message(
        "put-person-keys",
        Some(req),
        vec![
            Value::Bytes(space.0.to_vec()),
            Value::Array(records.iter().map(Record::value).collect()),
        ],
    )
}

pub(super) fn record(value: &Value) -> Result<Record, Unreadable> {
    let m = map(value)?;
    Ok(Record {
        person_key: fixed(field(m, 1)?)?,
        generation: uint(field(m, 2)?)?,
        writer: fixed(field(m, 3)?)?,
        wrapped: bytes(field(m, 4)?)?.to_vec(),
        signature: fixed(field(m, 5)?)?,
    })
}
