//! Two devices edit one rich-text field at once and sync both ways
//! (NOC-647): each keeps its own view, loads its editor's document from
//! the state its view folded, as a binding does, and edits it while the
//! other edits its own: it inserts paragraphs, empties one and replaces
//! the text of another. After each round both views receive the other's
//! change, one of them out of stamp order, so that one view folds the
//! field again in stamp order. Both then hold the same state bytes, the
//! same document as the union of both edits, every paragraph of it, and
//! a Markdown read that holds every paragraph's text.
#![cfg(ncdb_rich_text)]

mod rich_text_support;
mod support;

#[path = "support/space.rs"]
mod space;
#[path = "support/view.rs"]
mod view_support;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::cbor::{Key, Value};
use ncdb_core::change::{Change, Operation};
use ncdb_core::checks::SealChecks;
use ncdb_core::field::FieldType;
use ncdb_core::field_op;
use ncdb_core::ids::{ObjectId, SpaceId};
use ncdb_core::log::State;
use ncdb_core::membership::Role;
use ncdb_core::model_lock::{self, ModelLock};
use ncdb_core::rich_text::{RichText, client_id};
use ncdb_core::view::{FieldState, View};
use yrs::types::text::Text;
use yrs::types::xml::{XmlElementPrelim, XmlFragment, XmlIn, XmlOut, XmlTextPrelim};
use yrs::{Doc, Transact};

use rich_text_support::{ROOT, apply, doc, xml};
use space::Space;
use view_support::*;

const A: u8 = 1;
const B: u8 = 2;
const T: ObjectId = ObjectId([0x47; 16]);
const BODY: &str = "body";
const NONCE: [u8; 8] = [6; 8];

fn lock_with_body() -> ModelLock {
    let mut lock = lock();
    let mut field = lock.field(TASK, RANK).unwrap().clone();
    field.kind = model_lock::Kind::RichText;
    field.rule = 1;
    let task = lock.collections.get_mut(TASK).unwrap();
    task.fields.insert(BODY.into(), field);
    lock
}

fn client(who: u8) -> u64 {
    client_id(&space::id(who), &NONCE)
}

fn body_op(who: u8, update: &[u8]) -> Operation {
    let adds = !ncdb_core::rich_text::update::read(update)
        .unwrap()
        .runs
        .is_empty();
    let clients = match adds {
        true => [(Key::Unsigned(client(who)), Value::Bytes(NONCE.to_vec()))].into(),
        false => Default::default(),
    };
    Operation::new(
        T,
        TASK.to_owned(),
        Some(BODY.to_owned()),
        5,
        Some(Value::Map(
            [
                (Key::Unsigned(1), Value::Bytes(update.to_vec())),
                (Key::Unsigned(2), Value::Map(clients)),
            ]
            .into(),
        )),
    )
}

/// One device: its view, folding what it receives, and its editor's
/// document.
struct Device {
    who: u8,
    view: View,
    checks: SealChecks,
}

impl Device {
    fn new(who: u8, space: SpaceId, setup: &[Change]) -> Device {
        let mut device = Device {
            who,
            view: View::open_in_memory(&lock_with_body()).unwrap(),
            checks: SealChecks::new(space, space::key(who)),
        };
        for change in setup {
            device
                .view
                .receive(change.bytes(), &mut device.checks)
                .unwrap();
        }
        device
    }

    fn receive(&mut self, change: &Change) {
        self.view.receive(change.bytes(), &mut self.checks).unwrap();
    }

    /// Every one of `changes` folded with no operation parked: one that
    /// arrived before a change it builds on parks only until that one
    /// arrives.
    fn folded(&self, changes: &[&Change]) {
        for change in changes {
            assert_eq!(
                self.view.state(change.header().space, change.id()),
                Some(State::Folded { parked: vec![] }),
                "device {} folds change {} of member {:?}",
                self.who,
                change.header().sequence,
                change.header().author,
            );
        }
    }

    /// The body's state bytes, its document and its Markdown.
    fn body(&self, space: SpaceId) -> (Vec<u8>, Vec<u8>, String) {
        let row = self.view.get(space, TASK, T).unwrap().expect("the task");
        let Some(FieldState::RichText(state)) = row.fields.get(BODY) else {
            panic!("the body holds no rich-text state");
        };
        (
            RichText.state_bytes(state),
            state.document().to_vec(),
            RichText.read(state).markdown,
        )
    }

    /// The editor's document, loaded from what the view folded, writing
    /// under this device's client id, as a binding opens it.
    fn editor(&self, space: SpaceId) -> Doc {
        let editor = doc(client(self.who));
        let row = self.view.get(space, TASK, T).unwrap().expect("the task");
        if let Some(FieldState::RichText(state)) = row.fields.get(BODY) {
            apply(&editor, state.document());
        }
        editor
    }
}

/// Inserts a paragraph holding `text` at block `at`; returns the update.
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

/// Replaces the text of block `block` with `text`, or empties it when
/// `text` is empty; returns the update.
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

/// The document's paragraphs, as `<paragraph>` elements of its XML.
fn paragraphs(document: &[u8]) -> Vec<String> {
    let read = doc(0);
    apply(&read, document);
    let xml = xml(&read);
    xml.split("</paragraph>")
        .filter(|part| !part.is_empty())
        .map(|part| part.trim_start_matches("<paragraph>").to_owned())
        .collect()
}

/// Both devices folded `changes`, hold the same state, `expected` as their paragraphs, and
/// a Markdown read that holds each paragraph's text.
fn converged(a: &Device, b: &Device, space: SpaceId, changes: &[&Change], expected: &[&str]) {
    a.folded(changes);
    b.folded(changes);
    let (bytes_a, document_a, markdown_a) = a.body(space);
    let (bytes_b, document_b, markdown_b) = b.body(space);
    assert_eq!(paragraphs(&document_a), expected, "device A's paragraphs");
    assert_eq!(paragraphs(&document_b), expected, "device B's paragraphs");
    assert!(bytes_a == bytes_b, "both devices hold the same state bytes");
    assert_eq!(markdown_a, markdown_b);
    let mut rest = markdown_a.as_str();
    for paragraph in expected.iter().filter(|p| !p.is_empty()) {
        let at = rest
            .find(paragraph)
            .unwrap_or_else(|| panic!("the Markdown {markdown_a:?} lacks {paragraph:?}"));
        rest = &rest[at + paragraph.len()..];
    }
}

/// A space where A made B a writer, sent both the space key and created
/// the note.
fn space() -> (Space, Vec<Change>) {
    let mut space = Space::new(A);
    let genesis = space.genesis.clone();
    let add = space.add(A, B, Role::Writer, &[&genesis]);
    let to_a = space.envelope(A, A, &[&add]);
    let to_b = space.envelope(A, B, &[&add]);
    let create = space.sealed(A, vec![field_op::create(T, TASK)]);
    (space, vec![genesis, add, to_a, to_b, create])
}

#[test]
fn two_devices_that_insert_empty_and_replace_paragraphs_at_once_converge_on_every_paragraph() {
    let (mut space, setup) = space();
    let id = space.space;
    let mut a = Device::new(A, id, &setup);
    let mut b = Device::new(B, id, &setup);

    // A writes the note's two paragraphs; B receives them.
    let editor = a.editor(id);
    let first = insert_paragraph(&editor, 0, "Probieren wir das mal");
    let second = insert_paragraph(&editor, 1, "Und wie geht es weiter?");
    let start = space.sealed_at(A, 10 << 16, vec![body_op(A, &first), body_op(A, &second)]);
    a.receive(&start);
    b.receive(&start);
    converged(
        &a,
        &b,
        id,
        &[&start],
        &["Probieren wir das mal", "Und wie geht es weiter?"],
    );

    // Round 1, at once: A inserts an empty paragraph between the two;
    // B replaces the second's text and appends a paragraph. A's change is
    // stamped later, so A receives B's earlier one after its own and
    // folds the field again in stamp order.
    let (editor_a, editor_b) = (a.editor(id), b.editor(id));
    let by_a = space.sealed_at(
        A,
        21 << 16,
        vec![body_op(A, &insert_paragraph(&editor_a, 1, ""))],
    );
    let by_b = space.sealed_at(
        B,
        20 << 16,
        vec![
            body_op(B, &replace_text(&editor_b, 1, "Aha oder?")),
            body_op(B, &insert_paragraph(&editor_b, 2, "Ende")),
        ],
    );
    a.receive(&by_a);
    b.receive(&by_b);
    a.receive(&by_b);
    b.receive(&by_a);
    converged(
        &a,
        &b,
        id,
        &[&by_a, &by_b],
        &["Probieren wir das mal", "", "Aha oder?", "Ende"],
    );

    // Round 2, at once, B stamped later this time: A types into the empty
    // paragraph and empties the first; B inserts a paragraph before the
    // empty one and replaces the text of "Aha oder?".
    let (editor_a, editor_b) = (a.editor(id), b.editor(id));
    let by_a = space.sealed_at(
        A,
        30 << 16,
        vec![
            body_op(A, &replace_text(&editor_a, 1, "Neu")),
            body_op(A, &replace_text(&editor_a, 0, "")),
        ],
    );
    let by_b = space.sealed_at(
        B,
        31 << 16,
        vec![
            body_op(B, &insert_paragraph(&editor_b, 1, "Zwischen")),
            body_op(B, &replace_text(&editor_b, 3, "Aha, und weiter?")),
        ],
    );
    a.receive(&by_a);
    b.receive(&by_b);
    b.receive(&by_a);
    a.receive(&by_b);
    converged(
        &a,
        &b,
        id,
        &[&by_a, &by_b],
        &["", "Zwischen", "Neu", "Aha, und weiter?", "Ende"],
    );

    // Round 3: each device writes twice before it hears of the other,
    // and receives the other's two changes in reverse order.
    let (editor_a, editor_b) = (a.editor(id), b.editor(id));
    let a1 = space.sealed_at(
        A,
        40 << 16,
        vec![body_op(A, &replace_text(&editor_a, 0, "Wieder da"))],
    );
    let a2 = space.sealed_at(
        A,
        42 << 16,
        vec![body_op(A, &insert_paragraph(&editor_a, 5, "Schluss"))],
    );
    let b1 = space.sealed_at(
        B,
        41 << 16,
        vec![body_op(B, &replace_text(&editor_b, 4, ""))],
    );
    let b2 = space.sealed_at(
        B,
        43 << 16,
        vec![body_op(B, &insert_paragraph(&editor_b, 2, "Dazu"))],
    );
    for change in [&a1, &a2] {
        a.receive(change);
    }
    for change in [&b1, &b2] {
        b.receive(change);
    }
    for change in [&b2, &b1] {
        a.receive(change);
    }
    for change in [&a2, &a1] {
        b.receive(change);
    }
    converged(
        &a,
        &b,
        id,
        &[&a1, &a2, &b1, &b2],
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
