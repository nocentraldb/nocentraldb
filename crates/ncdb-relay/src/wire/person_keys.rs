//! `person-keys` and `put-person-keys` (RFC 0007, "Keys and the
//! person-key store"): the records as CBOR, and the pages of
//! `person-keys` ("Pages of person-key records"; NOC-1025).

use ncdb_core::cbor::{self, Value};
use ncdb_core::ids::{MemberId, SpaceId};

use super::{Fields, map, message, unsigned};
use crate::store::{PersonKeyId, PersonKeyRecord};

/// `person-keys {req, space, records, next}`, `next` only when more
/// records follow (RFC 0007, "Pages of person-key records").
pub fn person_keys(
    req: u64,
    space: SpaceId,
    records: &[PersonKeyRecord],
    next: Option<PersonKeyId>,
) -> Vec<u8> {
    let mut fields = vec![
        (3, Value::Bytes(space.0.to_vec())),
        (4, Value::Array(records.iter().map(record).collect())),
    ];
    if let Some(next) = next {
        fields.push((5, Value::Bytes(next.0.to_vec())));
    }
    message("person-keys", Some(req), fields)
}

/// A person-key record, `{1: person-key id, 2: generation, 3: writer
/// member id, 4: wrapped, 5: signature}`.
fn record(record: &PersonKeyRecord) -> Value {
    map(vec![
        (1, Value::Bytes(record.id.0.to_vec())),
        (2, Value::Unsigned(record.generation)),
        (3, Value::Bytes(record.writer.0.to_vec())),
        (4, Value::Bytes(record.wrapped.clone())),
        (5, Value::Bytes(record.signature.clone())),
    ])
}

/// The bytes a record adds to a `person-keys` message.
pub fn record_size(person_key: &PersonKeyRecord) -> usize {
    cbor::encode(&record(person_key)).len()
}

/// The most a `person-keys` message without records can take, whatever
/// its request id and `next`, plus the most its array's length can grow
/// (8 bytes).
pub fn person_keys_overhead(space: SpaceId) -> usize {
    person_keys(u64::MAX, space, &[], Some(PersonKeyId([0xff; 16]))).len() + 8
}

/// A person-key record: its five fields, and no other.
pub(super) fn read_record(value: Value) -> Option<PersonKeyRecord> {
    let Value::Map(map) = value else {
        return None;
    };
    let mut fields = Fields(map);
    let record = PersonKeyRecord {
        id: PersonKeyId(fields.array(1)?),
        generation: unsigned(fields.take(2)?)?,
        writer: MemberId(fields.array(3)?),
        wrapped: fields.bytes(4)?,
        signature: fields.bytes(5)?,
    };
    fields.0.is_empty().then_some(record)
}
