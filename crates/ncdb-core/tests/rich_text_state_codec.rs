//! A rich-text field's state bytes, as the fold writes them after every
//! operation, stay what they were before the state's encoding was written
//! by hand (NOC-635): the digest of every state a typing session folds
//! through, placeholders and a parked operation included, is pinned. And
//! reading the bytes back gives the state that wrote them.
#![cfg(ncdb_rich_text)]

mod rich_text_support;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::cbor::{Key, Value};
use ncdb_core::change::Operation;
use ncdb_core::clock::Hlc;
use ncdb_core::field::FieldType;
use ncdb_core::field_op::{Encoding, Origin};
use ncdb_core::ids::{ChangeId, MemberId, ObjectId, OperationId};
use ncdb_core::rich_text::{Edit, RichText, State, client_id, update};
use rich_text_support::{add_block, delete_text, doc, link, mark, type_text};
use sha2::{Digest, Sha256};

const ALICE: MemberId = MemberId([0xa; 32]);
const BOB: MemberId = MemberId([0xb; 32]);
const NONCE: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

fn edit(author: MemberId, n: u64, update: Vec<u8>) -> Edit {
    let client = client_id(&author, &NONCE);
    // Only a client the update adds items under is named with its nonce.
    let adds = !update::read(&update).expect("well-formed").runs.is_empty();
    let clients = match adds {
        true => [(Key::Unsigned(client), Value::Bytes(NONCE.to_vec()))].into(),
        false => Default::default(),
    };
    let operation = Operation::new(
        ObjectId([1; 16]),
        "notes".to_owned(),
        Some("body".to_owned()),
        5,
        Some(Value::Map(
            [
                (Key::Unsigned(1), Value::Bytes(update)),
                (Key::Unsigned(2), Value::Map(clients)),
            ]
            .into(),
        )),
    );
    let mut change = [0u8; 32];
    change[..8].copy_from_slice(&n.to_be_bytes());
    change[31] = author.0[0];
    let origin = Origin {
        id: OperationId {
            change: ChangeId(change),
            position: n % 3,
        },
        author,
        // Stamps above 2^32, so the state writes 8-byte integers too.
        stamp: Hlc((1 << 33) + n * 7919),
    };
    RichText
        .decode(&operation, origin)
        .unwrap_or_else(|e| panic!("{n}: {e:?}"))
}

/// Alice's session: blocks, typing, links with several attributes and
/// deletions, 300 operations.
fn session() -> Vec<Edit> {
    let alice = doc(client_id(&ALICE, &NONCE));
    let words = ["Ship ", "it ", "on ", "Friday ", "please, ", "or ", "not. "];
    let mut updates = vec![add_block(&alice, "paragraph", "A")];
    let (mut block, mut len) = (0u32, 1u32);
    for n in 1..300u32 {
        let update = match n {
            n if n % 37 == 0 => {
                block += 1;
                len = 1;
                add_block(&alice, "paragraph", "B")
            }
            n if n % 23 == 0 && len > 6 => mark(
                &alice,
                block,
                len - 5,
                4,
                "link",
                link("https://example.com/x"),
            ),
            n if n % 17 == 0 && len > 3 => {
                len -= 2;
                delete_text(&alice, block, len - 1, 2)
            }
            n => {
                let word = words[n as usize % words.len()];
                len += word.len() as u32;
                type_text(&alice, block, len - word.len() as u32, word)
            }
        };
        updates.push(update);
    }
    updates
        .into_iter()
        .enumerate()
        .map(|(n, update)| edit(ALICE, n as u64, update))
        .collect()
}

/// Bob's operations: one placed as a rejected change's placeholders, one
/// noted as parked.
fn bob() -> (Edit, Edit) {
    let bob = doc(client_id(&BOB, &NONCE));
    let first = add_block(&bob, "paragraph", "Bob's draft");
    let second = type_text(&bob, 0, 3, "!");
    (edit(BOB, 1000, first), edit(BOB, 1001, second))
}

/// The digest of the bytes of every state the fold passes through, and
/// a check that each reads back as the state that wrote it.
fn digest_of_every_state() -> [u8; 32] {
    let mut digest = Sha256::new();
    let mut state = State::default();
    let mut take = |state: &State| {
        let bytes = RichText.state_bytes(state);
        let read = State::from_bytes(&bytes).expect("the core's own bytes");
        assert!(read == *state, "the bytes read back as their state");
        assert_eq!(RichText.state_bytes(&read), bytes);
        digest.update((bytes.len() as u64).to_be_bytes());
        digest.update(&bytes);
    };
    take(&state);
    let (placed, parked) = bob();
    for (n, edit) in session().iter().enumerate() {
        RichText.try_apply(&mut state, edit).expect("folds");
        if n == 150 {
            RichText.place(&mut state, &placed);
        }
        if n == 200 {
            RichText.note_parked(&mut state, &parked);
        }
        take(&state);
    }
    digest.finalize().into()
}

#[test]
fn every_state_a_session_folds_through_keeps_its_bytes() {
    let digest = digest_of_every_state();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    // Taken on `main` before the hand-written encoding (NOC-635).
    assert_eq!(
        hex,
        "8720047d2bcc7553af7b5ee84cdf8d5428fea70b9446b4f2284d8ecf58e7ff21"
    );
}

#[test]
fn bytes_cut_short_or_with_a_byte_after_them_are_corrupt() {
    let mut state = State::default();
    for edit in session().iter().take(20) {
        RichText.try_apply(&mut state, edit).expect("folds");
    }
    let bytes = RichText.state_bytes(&state);
    assert!(State::from_bytes(&bytes).is_ok());
    for end in 0..bytes.len() {
        assert!(State::from_bytes(&bytes[..end]).is_err(), "cut at {end}");
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(State::from_bytes(&longer).is_err());
}
