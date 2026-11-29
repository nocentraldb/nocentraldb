//! The two devices of `tests/rich_text_two_devices.rs` (NOC-647), folded
//! once through the state's hand-written encoding and once through the
//! general encoder it replaced (NOC-635): each copy reads its state from
//! the bytes it wrote before every operation, as the view does, and folds
//! the whole field again in stamp order when an operation arrives that is
//! earlier than one it holds. After every arrival the two encodings hold
//! the same bytes and the same document, and after every round both
//! devices hold every paragraph.

use yrs::types::text::Text;
use yrs::types::xml::{XmlElementPrelim, XmlFragment, XmlIn, XmlOut, XmlTextPrelim};
use yrs::updates::decoder::Decode;
use yrs::{Doc, GetString, OffsetKind, Options, Transact, Update};

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use super::{Corrupt, State, codec, reference};
use crate::cbor::{Key, Value};
use crate::change::Operation;
use crate::clock::Hlc;
use crate::field_op::{Encoding, Origin};
use crate::ids::{ChangeId, MemberId, ObjectId, OperationId};
use crate::rich_text::{Edit, RichText, client_id};

const ROOT: &str = "default";
const NONCE: [u8; 8] = [6; 8];
const A: MemberId = MemberId([0xa; 32]);
const B: MemberId = MemberId([0xb; 32]);

/// One way to write and read the state.
#[derive(Clone, Copy)]
struct Way {
    write: fn(&State) -> Vec<u8>,
    read: fn(&[u8]) -> Result<State, Corrupt>,
}

const CODEC: Way = Way {
    write: codec::encode,
    read: codec::decode,
};
const REFERENCE: Way = Way {
    write: reference::bytes,
    read: reference::from_bytes,
};

/// One device's copy under one encoding: the bytes it stores and the
/// edits it received.
struct Copy {
    encoding: Way,
    bytes: Vec<u8>,
    received: Vec<Edit>,
}

impl Copy {
    fn new(encoding: Way) -> Copy {
        Copy {
            encoding,
            bytes: (encoding.write)(&State::default()),
            received: Vec::new(),
        }
    }

    fn state(&self) -> State {
        (self.encoding.read)(&self.bytes).expect("the copy's own bytes")
    }

    /// Folds `edit` as it arrives, or the whole field again in stamp
    /// order when it is earlier than one received before; the state goes
    /// through its bytes before every operation.
    fn receive(&mut self, edit: &Edit) {
        let earlier = self.received.iter().any(|r| r.order() > edit.order());
        self.received.push(edit.clone());
        if earlier {
            self.received.sort_by_key(Edit::order);
            self.bytes = (self.encoding.write)(&State::default());
            for r in self.received.clone() {
                self.fold(&r);
            }
        } else {
            self.fold(edit);
        }
    }

    fn fold(&mut self, edit: &Edit) {
        let mut state = self.state();
        // An edit that builds on one still to arrive parks until then.
        let _ = RichText.try_apply(&mut state, edit);
        self.bytes = (self.encoding.write)(&state);
    }
}

/// One device, folded under both encodings.
struct Device {
    member: MemberId,
    codec: Copy,
    reference: Copy,
}

impl Device {
    fn new(member: MemberId) -> Device {
        Device {
            member,
            codec: Copy::new(CODEC),
            reference: Copy::new(REFERENCE),
        }
    }

    fn receive(&mut self, edit: &Edit, step: &str) {
        self.codec.receive(edit);
        self.reference.receive(edit);
        assert!(
            self.codec.bytes == self.reference.bytes,
            "{step}: both encodings hold the same bytes"
        );
        let (ours, theirs) = (self.codec.state(), self.reference.state());
        assert!(ours == theirs, "{step}: both read back the same state");
        assert_eq!(
            paragraphs(ours.document()),
            paragraphs(theirs.document()),
            "{step}: both fold the same document"
        );
    }

    /// The editor's document, loaded from what this device folded.
    fn editor(&self) -> Doc {
        let editor = doc(client_id(&self.member, &NONCE));
        let state = self.codec.state();
        if !state.document().is_empty() {
            apply(&editor, state.document());
        }
        editor
    }
}

fn doc(client: u64) -> Doc {
    let doc = Doc::with_options(Options {
        client_id: yrs::ClientID::new(client),
        offset_kind: OffsetKind::Utf16,
        ..Options::default()
    });
    let _ = doc.get_or_insert_xml_fragment(ROOT);
    doc
}

fn apply(doc: &Doc, update: &[u8]) {
    let update = Update::decode_v1(update).expect("an update Yrs wrote");
    doc.transact_mut().apply_update(update).expect("applies");
}

fn insert_paragraph(editor: &Doc, at: u32, text: &str) -> Vec<u8> {
    let root = editor.get_or_insert_xml_fragment(ROOT);
    let mut txn = editor.transact_mut();
    root.insert(
        &mut txn,
        at,
        XmlElementPrelim::new("paragraph", [XmlIn::from(XmlTextPrelim::new(text))]),
    );
    txn.encode_update_v1()
}

fn replace_text(editor: &Doc, block: u32, text: &str) -> Vec<u8> {
    let root = editor.get_or_insert_xml_fragment(ROOT);
    let mut txn = editor.transact_mut();
    let Some(XmlOut::Element(paragraph)) = root.get(&txn, block) else {
        panic!("block {block} is a paragraph");
    };
    let Some(XmlOut::Text(t)) = paragraph.get(&txn, 0) else {
        panic!("block {block} holds text");
    };
    let len = t.len(&txn);
    t.remove_range(&mut txn, 0, len);
    if !text.is_empty() {
        t.insert(&mut txn, 0, text);
    }
    txn.encode_update_v1()
}

fn paragraphs(document: &[u8]) -> Vec<String> {
    let read = doc(0);
    if !document.is_empty() {
        apply(&read, document);
    }
    let root = read.get_or_insert_xml_fragment(ROOT);
    let xml = root.get_string(&read.transact());
    xml.split("</paragraph>")
        .filter(|part| !part.is_empty())
        .map(|part| part.trim_start_matches("<paragraph>").to_owned())
        .collect()
}

/// The edit `author`'s change `n` carries at `position`, stamped `clock`.
fn edit(author: MemberId, n: u8, position: u64, clock: u64, update: Vec<u8>) -> Edit {
    let client = client_id(&author, &NONCE);
    let adds = !crate::rich_text::update::read(&update)
        .expect("well-formed")
        .runs
        .is_empty();
    let clients = match adds {
        true => [(Key::Unsigned(client), Value::Bytes(NONCE.to_vec()))].into(),
        false => Default::default(),
    };
    let operation = Operation::new(
        ObjectId([0x47; 16]),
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
    let mut change = [n; 32];
    change[0] = author.0[0];
    let origin = Origin {
        id: OperationId {
            change: ChangeId(change),
            position,
        },
        author,
        stamp: Hlc(clock << 16),
    };
    RichText.decode(&operation, origin).expect("an honest edit")
}

fn converged(a: &Device, b: &Device, expected: &[&str]) {
    for device in [a, b] {
        assert_eq!(paragraphs(device.codec.state().document()), expected);
    }
    assert!(
        a.codec.bytes == b.codec.bytes,
        "both devices hold the same bytes"
    );
}

#[test]
fn two_devices_fold_to_the_same_bytes_and_documents_under_both_encodings_at_every_step() {
    let (mut a, mut b) = (Device::new(A), Device::new(B));
    let both = |a: &mut Device, b: &mut Device, edits: &[&Edit], step: &str| {
        for edit in edits {
            a.receive(edit, step);
            b.receive(edit, step);
        }
    };

    let editor = a.editor();
    let start = [
        edit(
            A,
            1,
            0,
            10,
            insert_paragraph(&editor, 0, "Probieren wir das mal"),
        ),
        edit(
            A,
            1,
            1,
            10,
            insert_paragraph(&editor, 1, "Und wie geht es weiter?"),
        ),
    ];
    both(&mut a, &mut b, &[&start[0], &start[1]], "start");
    converged(
        &a,
        &b,
        &["Probieren wir das mal", "Und wie geht es weiter?"],
    );

    // Round 1: A inserts an empty paragraph; B, stamped earlier, replaces
    // the second's text and appends one.
    let (editor_a, editor_b) = (a.editor(), b.editor());
    let by_a = edit(A, 2, 0, 21, insert_paragraph(&editor_a, 1, ""));
    let by_b = [
        edit(B, 3, 0, 20, replace_text(&editor_b, 1, "Aha oder?")),
        edit(B, 3, 1, 20, insert_paragraph(&editor_b, 2, "Ende")),
    ];
    a.receive(&by_a, "round 1, A's own");
    b.receive(&by_b[0], "round 1, B's own");
    b.receive(&by_b[1], "round 1, B's own");
    a.receive(&by_b[0], "round 1, B's on A");
    a.receive(&by_b[1], "round 1, B's on A");
    b.receive(&by_a, "round 1, A's on B");
    converged(&a, &b, &["Probieren wir das mal", "", "Aha oder?", "Ende"]);

    // Round 2: A types into the empty paragraph and empties the first; B,
    // stamped later, inserts one before the empty one and replaces text.
    let (editor_a, editor_b) = (a.editor(), b.editor());
    let by_a = [
        edit(A, 4, 0, 30, replace_text(&editor_a, 1, "Neu")),
        edit(A, 4, 1, 30, replace_text(&editor_a, 0, "")),
    ];
    let by_b = [
        edit(B, 5, 0, 31, insert_paragraph(&editor_b, 1, "Zwischen")),
        edit(B, 5, 1, 31, replace_text(&editor_b, 3, "Aha, und weiter?")),
    ];
    for e in &by_a {
        a.receive(e, "round 2, A's own");
    }
    for e in &by_b {
        b.receive(e, "round 2, B's own");
    }
    for e in &by_a {
        b.receive(e, "round 2, A's on B");
    }
    for e in &by_b {
        a.receive(e, "round 2, B's on A");
    }
    converged(&a, &b, &["", "Zwischen", "Neu", "Aha, und weiter?", "Ende"]);

    // Round 3: two changes each, received by the other in reverse order.
    let (editor_a, editor_b) = (a.editor(), b.editor());
    let a1 = edit(A, 6, 0, 40, replace_text(&editor_a, 0, "Wieder da"));
    let a2 = edit(A, 7, 0, 42, insert_paragraph(&editor_a, 5, "Schluss"));
    let b1 = edit(B, 8, 0, 41, replace_text(&editor_b, 4, ""));
    let b2 = edit(B, 9, 0, 43, insert_paragraph(&editor_b, 2, "Dazu"));
    for e in [&a1, &a2] {
        a.receive(e, "round 3, A's own");
    }
    for e in [&b1, &b2] {
        b.receive(e, "round 3, B's own");
    }
    for e in [&b2, &b1] {
        a.receive(e, "round 3, B's on A");
    }
    for e in [&a2, &a1] {
        b.receive(e, "round 3, A's on B");
    }
    converged(
        &a,
        &b,
        &[
            "Wieder da",
            "Zwischen",
            "Dazu",
            "Neu",
            "Aha, und weiter?",
            "",
            "Schluss",
        ],
    );
}
