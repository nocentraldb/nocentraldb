//! Yjs and Yrs agree (RFC 0013, "How rich text meets the plugin contract",
//! C3): the updates Yjs 13.6.33 wrote for two members, folded by the core
//! with Yrs as the view folds them, in stamp order whatever order they
//! arrive in, reach the document a Yjs document reaches, and
//! read as the XML Yjs writes of it, in Markdown and as plain text,
//! because the editor shows Yjs's result while every member folds with
//! Yrs. The same document: the same items with the same
//! content, as the core's own reading of the encoding sees them, and the
//! same deletions. Not the same bytes: Yjs writes the delete set's clients
//! from the largest id down, Yrs from the smallest up. tests/vectors/rich-text/generate.mjs wrote
//! the files with Yjs itself. An upgrade of Yjs or Yrs must pass them
//! unchanged; one that does not changes rule 1.
#![cfg(ncdb_rich_text)]

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::cbor::{Key, Value};
use ncdb_core::change::Operation;
use ncdb_core::clock::Hlc;
use ncdb_core::field::FieldType;
use ncdb_core::field_op::{Encoding, Origin};
use ncdb_core::ids::{ChangeId, MemberId, ObjectId, OperationId};
use ncdb_core::rich_text::{RichText, State, client_id, update};

const UPDATES: &str = include_str!("vectors/rich-text/updates.txt");
const STATE: &str = include_str!("vectors/rich-text/state.hex");
const XML: &str = include_str!("vectors/rich-text/document.xml");

/// `document.xml`, the document Yjs reaches, as the core reads it in
/// Markdown: the heading's level is text, so the heading reads as a tag.
const MARKDOWN: &str = "<heading level=\"2\">Notes</heading>\n\nship on **Friday**.";

const NONCE: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

/// The characters of `xml`, without its tags.
fn characters(xml: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in xml.trim().chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

fn hex(text: &str) -> Vec<u8> {
    let text = text.trim();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// The vectors' operations: each member's updates, as operation 5 of a
/// change it signed.
fn edits() -> Vec<ncdb_core::rich_text::Edit> {
    UPDATES
        .lines()
        .enumerate()
        .map(|(n, line)| {
            let (who, bytes) = line.split_once(' ').unwrap();
            let author = MemberId([if who == "alice" { 0x0a } else { 0x0b }; 32]);
            let update_bytes = hex(bytes);
            let adds = !update::read(&update_bytes).unwrap().runs.is_empty();
            let clients = match adds {
                true => [(
                    Key::Unsigned(client_id(&author, &NONCE)),
                    Value::Bytes(NONCE.to_vec()),
                )]
                .into(),
                false => Default::default(),
            };
            let operation = Operation::new(
                ObjectId([1; 16]),
                "notes".into(),
                Some("body".into()),
                5,
                Some(Value::Map(
                    [
                        (Key::Unsigned(1), Value::Bytes(update_bytes)),
                        (Key::Unsigned(2), Value::Map(clients)),
                    ]
                    .into(),
                )),
            );
            let origin = Origin {
                id: OperationId {
                    change: ChangeId([n as u8; 32]),
                    position: 0,
                },
                author,
                stamp: Hlc(n as u64),
            };
            RichText
                .decode(&operation, origin)
                .expect("Yjs's update decodes")
        })
        .collect()
}

/// The field after `edits` arrive in `order`, as the view folds it: each
/// as it arrives, and the whole field again in stamp order when one
/// arrives that is earlier than one received before (RFC 0013, "Folding").
fn as_the_view_folds(edits: &[ncdb_core::rich_text::Edit], order: &[usize]) -> State {
    let mut received: Vec<usize> = Vec::new();
    let mut state = State::default();
    for &i in order {
        let earlier = received
            .iter()
            .any(|&r| edits[r].order() > edits[i].order());
        received.push(i);
        if earlier {
            received.sort_by_key(|&r| edits[r].order());
            state = State::default();
            for &r in &received {
                RichText.apply(&mut state, &edits[r]);
            }
        } else {
            RichText.apply(&mut state, &edits[i]);
        }
    }
    state
}

#[test]
fn yrs_reaches_yjss_state_and_reads_as_its_xml_in_every_order() {
    let edits = edits();
    assert_eq!(edits.len(), 10);
    let n = edits.len();
    let orders: Vec<Vec<usize>> = vec![
        (0..n).collect(),
        (0..n).rev().collect(),
        (0..n).step_by(2).chain((1..n).step_by(2)).collect(),
    ];
    for order in orders {
        let state = as_the_view_folds(&edits, &order);
        let ours = update::read(state.document()).unwrap();
        let yjs = update::read(&hex(STATE)).unwrap();
        assert_eq!(ours, yjs, "order {order:?}");
        let read = RichText.read(&state);
        assert_eq!(read.markdown, MARKDOWN, "order {order:?}");
        assert_eq!(
            read.text.replace('\n', ""),
            characters(XML),
            "order {order:?}"
        );
    }
}
