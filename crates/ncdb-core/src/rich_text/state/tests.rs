//! The hand-written encoding of the state writes the bytes the profile's
//! general encoder wrote, and reads exactly what it read (NOC-635): every
//! state as the same bytes, and every input, the core's own bytes or not,
//! as the same state or as corrupt.

use std::collections::BTreeMap;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use super::{Corrupt, Record, State, codec, reference};
use crate::clock::Hlc;
use crate::ids::{ChangeId, MemberId, OperationId};
use crate::rich_text::update::{Range, Run};

/// xorshift64*: the same numbers on every platform.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// A number around each width CBOR writes an integer in.
    fn number(&mut self) -> u64 {
        let edges = [0, 23, 24, 255, 256, 65_535, 65_536, u64::from(u32::MAX)];
        match self.below(4) {
            0 => edges[self.below(edges.len() as u64) as usize] + self.below(2),
            1 => self.below(1 << 30),
            2 => self.next(),
            _ => u64::MAX - self.below(2),
        }
    }

    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        std::array::from_fn(|_| self.next() as u8)
    }

    fn id(&mut self) -> OperationId {
        let mut change = [0; 32];
        // Few distinct changes, so that ids share a change.
        change[0] = self.below(4) as u8;
        OperationId {
            change: ChangeId(change),
            position: self.number(),
        }
    }

    fn range(&mut self) -> Range {
        Range {
            client: self.number(),
            clock: self.number(),
            len: self.number(),
        }
    }

    fn record(&mut self) -> Record {
        Record {
            author: MemberId(self.bytes()),
            stamp: Hlc(self.number()),
            runs: (0..self.below(4))
                .map(|_| Run {
                    range: self.range(),
                    digest: self.bytes(),
                })
                .collect(),
            deletes: (0..self.below(4)).map(|_| self.range()).collect(),
        }
    }

    fn records(&mut self, most: u64) -> BTreeMap<OperationId, Record> {
        (0..self.below(most + 1))
            .map(|_| (self.id(), self.record()))
            .collect()
    }

    fn state(&mut self) -> State {
        let lengths = [0, 1, 23, 24, 255, 256, 300, 65_536];
        let document = vec![0x5a; lengths[self.below(lengths.len() as u64) as usize]];
        State {
            document,
            edits: self.records(5),
            clients: (0..self.below(4))
                .map(|_| (self.number(), self.bytes()))
                .collect(),
            placeholders: match self.below(3) {
                0 => self.records(3),
                _ => BTreeMap::new(),
            },
            parked: (self.below(2) == 0)
                .then(|| (Hlc(self.number()), MemberId(self.bytes()), self.id())),
            loaded: Default::default(),
        }
    }
}

/// Asserts that `bytes` read as before; returns whether they read as a
/// state.
fn same_reading(bytes: &[u8]) -> bool {
    let ours: Result<State, Corrupt> = codec::decode(bytes);
    assert!(
        ours == reference::from_bytes(bytes),
        "{} bytes",
        bytes.len()
    );
    ours.is_ok()
}

#[test]
fn every_state_is_written_as_the_general_encoder_wrote_it() {
    let mut numbers = Numbers(0x0635);
    for _ in 0..2_000 {
        let state = numbers.state();
        assert_eq!(codec::encode(&state), reference::bytes(&state));
    }
    assert_eq!(
        codec::encode(&State::default()),
        reference::bytes(&State::default())
    );
}

#[test]
fn the_core_s_own_bytes_read_back_as_their_state() {
    let mut numbers = Numbers(0x5f);
    for _ in 0..500 {
        let state = numbers.state();
        let bytes = reference::bytes(&state);
        assert!(codec::decode(&bytes) == Ok(state));
    }
}

#[test]
fn bytes_cut_short_changed_or_longer_read_as_they_read_before() {
    let mut numbers = Numbers(0xc0de);
    let mut states = 0;
    for _ in 0..60 {
        let mut state = numbers.state();
        state.document.truncate(40);
        let bytes = reference::bytes(&state);
        for end in 0..bytes.len() {
            same_reading(&bytes[..end]);
        }
        for at in 0..bytes.len() {
            for flip in [0x01, 0x02, 0x04, 0x08, 0x10, 0x18, 0x20, 0x40, 0x80, 0xff] {
                let mut changed = bytes.clone();
                changed[at] ^= flip;
                states += usize::from(same_reading(&changed));
            }
            let mut shorter = bytes.clone();
            shorter.remove(at);
            same_reading(&shorter);
            let mut longer = bytes.clone();
            longer.insert(at, numbers.next() as u8);
            same_reading(&longer);
        }
    }
    // Some changed bytes are states too: an id or a number changed.
    assert!(states > 0);
}

/// Canonical CBOR that is no state the core writes, and bytes that are no
/// canonical CBOR, built by hand.
#[test]
fn bytes_no_core_wrote_read_as_they_read_before() {
    let id = |n: u8| [0x82, 0x58, 0x20].into_iter().chain([n; 32]).chain([0x00]);
    let record = |n: u8| {
        [0x85]
            .into_iter()
            .chain(id(n))
            .chain([0x58, 0x20])
            .chain([7; 32])
            .chain([0x01, 0x80, 0x80])
            .collect::<Vec<u8>>()
    };
    let state = |edits: &[Vec<u8>], tail: &[u8], keys: u8| {
        let mut bytes = vec![0xa0 + keys, 0x01, 0x40, 0x02, 0x80 + edits.len() as u8];
        for edit in edits {
            bytes.extend(edit);
        }
        bytes.extend([0x03, 0xa0]);
        bytes.extend(tail);
        bytes
    };
    let cases = [
        state(&[record(1), record(2)], &[], 3),
        // Operations out of id order, and one id twice.
        state(&[record(2), record(1)], &[], 3),
        state(&[record(1), record(1)], &[], 3),
        // An empty key 4, an unknown key 6, and key 5 with a record.
        state(&[], &[0x04, 0x80], 4),
        state(&[], &[0x06, 0x00], 4),
        state(
            &[],
            &[0x05].into_iter().chain(record(3)).collect::<Vec<_>>(),
            4,
        ),
        // A text key, a negative integer, a non-minimal integer, an
        // indefinite array, a tag and a float.
        vec![0xa1, 0x61, 0x61, 0x00],
        vec![
            0xa3, 0x01, 0x40, 0x02, 0x80, 0x03, 0xa1, 0x20, 0x48, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
        vec![
            0xa3, 0x01, 0x40, 0x02, 0x80, 0x03, 0xa1, 0x18, 0x01, 0x48, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
        vec![0xa3, 0x01, 0x40, 0x02, 0x9f, 0xff, 0x03, 0xa0],
        vec![0xa3, 0x01, 0xc0, 0x40, 0x02, 0x80, 0x03, 0xa0],
        vec![0xa3, 0x01, 0x40, 0x02, 0x80, 0x03, 0xf9, 0x00, 0x00],
        // Keys out of order, and a key twice.
        vec![0xa3, 0x02, 0x80, 0x01, 0x40, 0x03, 0xa0],
        vec![0xa3, 0x01, 0x40, 0x01, 0x40, 0x03, 0xa0],
        // Clients out of order.
        vec![
            0xa3, 0x01, 0x40, 0x02, 0x80, 0x03, 0xa2, 0x02, 0x48, 0, 0, 0, 0, 0, 0, 0, 0, 0x01,
            0x48, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
    ];
    let read: Vec<bool> = cases.iter().map(|bytes| same_reading(bytes)).collect();
    // Operations in any id order, or one id twice, read as a state.
    assert_eq!(read[..3], [true, true, true]);
    assert!(read[3..].iter().all(|read| !read));
}
