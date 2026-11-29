//! The state's canonical CBOR, written and read by hand for its one shape
//! (NOC-635). The fold reads and writes the whole state for every
//! operation, and the general encoder builds a value for every number and
//! byte string of every record; this writes into one buffer and reads
//! without building values.
//!
//! The bytes are the profile's canonical CBOR (RFC 0002, "The canonical
//! encoding"), the same that [`crate::cbor::encode`] writes for the state
//! as a value: definite, minimal lengths and integers, and map keys in
//! ascending order. Reading accepts exactly what decoding the bytes as
//! canonical CBOR and then as a state did: a head that is not minimal, a
//! value of another type, a key out of order or twice, a byte after the
//! state, every other form is [`Corrupt`]. Operations may come in any id
//! order and an id may come twice, the later one kept, as before.

use std::collections::BTreeMap;

use super::{CLIENTS, Corrupt, DOCUMENT, EDITS, PARKED, PLACEHOLDERS, Record, State};
use crate::clock::Hlc;
use crate::ids::{ChangeId, MemberId, OperationId};
use crate::rich_text::update::{Range, Run};

/// CBOR's major types the state uses.
const UNSIGNED: u8 = 0;
const BYTES: u8 = 2;
const ARRAY: u8 = 4;
const MAP: u8 = 5;

/// About what a record takes, so that the buffer rarely grows.
const RECORD_SIZE: usize = 128;

/// The state's canonical CBOR, as [`State::bytes`] documents it.
pub(super) fn encode(state: &State) -> Vec<u8> {
    let records = state.edits.len() + state.placeholders.len();
    let mut out = Vec::with_capacity(state.document.len() + records * RECORD_SIZE + 64);
    let keys = 3 + u64::from(!state.placeholders.is_empty()) + u64::from(state.parked.is_some());
    head(&mut out, MAP, keys);
    head(&mut out, UNSIGNED, DOCUMENT);
    bytes(&mut out, &state.document);
    head(&mut out, UNSIGNED, EDITS);
    records_to(&mut out, &state.edits);
    head(&mut out, UNSIGNED, CLIENTS);
    head(&mut out, MAP, state.clients.len() as u64);
    for (client, nonce) in &state.clients {
        head(&mut out, UNSIGNED, *client);
        bytes(&mut out, nonce);
    }
    if !state.placeholders.is_empty() {
        head(&mut out, UNSIGNED, PLACEHOLDERS);
        records_to(&mut out, &state.placeholders);
    }
    if let Some((stamp, author, id)) = &state.parked {
        head(&mut out, UNSIGNED, PARKED);
        head(&mut out, ARRAY, 3);
        id_to(&mut out, id);
        bytes(&mut out, &author.0);
        head(&mut out, UNSIGNED, stamp.0);
    }
    out
}

/// A head with its argument in the shortest form.
fn head(out: &mut Vec<u8>, major: u8, n: u64) {
    let major = major << 5;
    match n {
        0..24 => out.push(major | n as u8),
        24..0x100 => out.extend([major | 24, n as u8]),
        0x100..0x1_0000 => {
            out.push(major | 25);
            out.extend((n as u16).to_be_bytes());
        }
        0x1_0000..0x1_0000_0000 => {
            out.push(major | 26);
            out.extend((n as u32).to_be_bytes());
        }
        _ => {
            out.push(major | 27);
            out.extend(n.to_be_bytes());
        }
    }
}

fn bytes(out: &mut Vec<u8>, value: &[u8]) {
    head(out, BYTES, value.len() as u64);
    out.extend_from_slice(value);
}

fn id_to(out: &mut Vec<u8>, id: &OperationId) {
    head(out, ARRAY, 2);
    bytes(out, &id.change.0);
    head(out, UNSIGNED, id.position);
}

fn range_to(out: &mut Vec<u8>, range: &Range, len: u64) {
    head(out, ARRAY, len);
    head(out, UNSIGNED, range.client);
    head(out, UNSIGNED, range.clock);
    head(out, UNSIGNED, range.len);
}

fn records_to(out: &mut Vec<u8>, records: &BTreeMap<OperationId, Record>) {
    head(out, ARRAY, records.len() as u64);
    for (id, record) in records {
        head(out, ARRAY, 5);
        id_to(out, id);
        bytes(out, &record.author.0);
        head(out, UNSIGNED, record.stamp.0);
        head(out, ARRAY, record.runs.len() as u64);
        for run in &record.runs {
            range_to(out, &run.range, 4);
            bytes(out, &run.digest);
        }
        head(out, ARRAY, record.deletes.len() as u64);
        for range in &record.deletes {
            range_to(out, range, 3);
        }
    }
}

/// Reads the bytes [`encode`] writes; see the module for what else it
/// accepts.
pub(super) fn decode(input: &[u8]) -> Result<State, Corrupt> {
    let mut reader = Reader { input, at: 0 };
    let state = reader.state()?;
    match reader.at == input.len() {
        true => Ok(state),
        false => Err(Corrupt),
    }
}

struct Reader<'a> {
    input: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8, Corrupt> {
        let byte = *self.input.get(self.at).ok_or(Corrupt)?;
        self.at += 1;
        Ok(byte)
    }

    fn take(&mut self, n: u64) -> Result<&'a [u8], Corrupt> {
        let n = usize::try_from(n).map_err(|_| Corrupt)?;
        if n > self.input.len() - self.at {
            return Err(Corrupt);
        }
        let taken = &self.input[self.at..self.at + n];
        self.at += n;
        Ok(taken)
    }

    /// A head of major type `major`, its argument in the shortest form.
    fn head(&mut self, major: u8) -> Result<u64, Corrupt> {
        let initial = self.byte()?;
        if initial >> 5 != major {
            return Err(Corrupt);
        }
        let (n, least) = match initial & 0x1f {
            info @ 0..24 => return Ok(u64::from(info)),
            24 => (u64::from(self.byte()?), 24),
            25 => (be(self.take(2)?), 0x100),
            26 => (be(self.take(4)?), 0x1_0000),
            27 => (be(self.take(8)?), 0x1_0000_0000),
            _ => return Err(Corrupt),
        };
        match n >= least {
            true => Ok(n),
            false => Err(Corrupt),
        }
    }

    fn unsigned(&mut self) -> Result<u64, Corrupt> {
        self.head(UNSIGNED)
    }

    fn bytes(&mut self) -> Result<&'a [u8], Corrupt> {
        let n = self.head(BYTES)?;
        self.take(n)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], Corrupt> {
        self.bytes()?.try_into().map_err(|_| Corrupt)
    }

    /// An array's head; `Some(n)` asks for exactly `n` items.
    fn array(&mut self, exactly: Option<u64>) -> Result<u64, Corrupt> {
        let n = self.head(ARRAY)?;
        match exactly {
            Some(len) if len != n => Err(Corrupt),
            _ => Ok(n),
        }
    }

    /// A count of items that each take at least one byte: one that cannot
    /// fit in what is left is corrupt before anything is reserved for it.
    fn count(&self, n: u64) -> Result<usize, Corrupt> {
        match usize::try_from(n) {
            Ok(n) if n <= self.input.len() - self.at => Ok(n),
            _ => Err(Corrupt),
        }
    }

    fn state(&mut self) -> Result<State, Corrupt> {
        let keys = self.head(MAP)?;
        let mut state = State::default();
        let mut seen = Vec::new();
        for _ in 0..keys {
            let key = self.unsigned()?;
            if seen.last().is_some_and(|last| *last >= key) {
                return Err(Corrupt);
            }
            seen.push(key);
            match key {
                DOCUMENT => state.document = self.bytes()?.to_vec(),
                EDITS => state.edits = self.records()?,
                CLIENTS => {
                    let n = self.head(MAP)?;
                    let mut last = None;
                    for _ in 0..n {
                        let client = self.unsigned()?;
                        if last.is_some_and(|last| last >= client) {
                            return Err(Corrupt);
                        }
                        last = Some(client);
                        state.clients.insert(client, self.fixed()?);
                    }
                }
                PLACEHOLDERS => {
                    state.placeholders = self.records()?;
                    // Written only when the state holds one.
                    if state.placeholders.is_empty() {
                        return Err(Corrupt);
                    }
                }
                PARKED => {
                    self.array(Some(3))?;
                    let id = self.id()?;
                    let author = MemberId(self.fixed()?);
                    state.parked = Some((Hlc(self.unsigned()?), author, id));
                }
                _ => return Err(Corrupt),
            }
        }
        match seen.starts_with(&[DOCUMENT, EDITS, CLIENTS]) {
            true => Ok(state),
            false => Err(Corrupt),
        }
    }

    fn id(&mut self) -> Result<OperationId, Corrupt> {
        self.array(Some(2))?;
        let change = ChangeId(self.fixed()?);
        Ok(OperationId {
            change,
            position: self.unsigned()?,
        })
    }

    fn range(&mut self) -> Result<Range, Corrupt> {
        Ok(Range {
            client: self.unsigned()?,
            clock: self.unsigned()?,
            len: self.unsigned()?,
        })
    }

    fn records(&mut self) -> Result<BTreeMap<OperationId, Record>, Corrupt> {
        let n = self.array(None)?;
        let mut records = Vec::with_capacity(self.count(n)?);
        for _ in 0..n {
            self.array(Some(5))?;
            let id = self.id()?;
            let author = MemberId(self.fixed()?);
            let stamp = Hlc(self.unsigned()?);
            let runs = self.array(None)?;
            let mut record = Record {
                author,
                stamp,
                runs: Vec::with_capacity(self.count(runs)?),
                deletes: Vec::new(),
            };
            for _ in 0..runs {
                self.array(Some(4))?;
                let range = self.range()?;
                record.runs.push(Run {
                    range,
                    digest: self.fixed()?,
                });
            }
            let deletes = self.array(None)?;
            record.deletes.reserve(self.count(deletes)?);
            for _ in 0..deletes {
                self.array(Some(3))?;
                record.deletes.push(self.range()?);
            }
            records.push((id, record));
        }
        // Built in one pass from records in id order, as the core writes
        // them; an id twice keeps the later record, as before.
        Ok(BTreeMap::from_iter(records))
    }
}

/// A big-endian number of up to eight bytes.
fn be(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0, |n, byte| (n << 8) | u64::from(*byte))
}
