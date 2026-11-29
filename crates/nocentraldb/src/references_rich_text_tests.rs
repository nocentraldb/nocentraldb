//! A rich-text field of an edge that `follow` replaces (RFC 0018, "An end
//! that moves"; Carsten, 2026-11-29, NOC-622 Q2 A): the edge of the new
//! ends gets the document re-created, as a move re-creates it (RFC 0016,
//! "Its rich-text fields").
//!
//! Built only with the compiler cfg `ncdb_rich_text` (NOC-468).

use yrs::types::xml::{XmlElementPrelim, XmlFragment, XmlTextPrelim};
use yrs::updates::decoder::Decode;
use yrs::{ClientID, Doc, GetString, Options, ReadTxn, Transact};

use crate::db::{Db, OpenOptions};
use crate::members::tests::now;
use crate::rich_text::{self, RichTextUpdate};
use crate::value::{Reference, Value};

const LOCK: &str = include_str!("../tests/model/model.lock.json");

/// The test lock, with a rich-text `body` on the edge `projectAreas`.
fn lock() -> String {
    let note = r#""note": { "rule": 1, "since": 4, "type": "ncdb/string" },"#;
    assert!(LOCK.contains(note));
    LOCK.replacen(
        note,
        &format!(r#"{note} "body": {{ "rule": 1, "since": 4, "type": "ncdb/richText" }},"#),
        1,
    )
}

/// The text of a document's root fragment.
fn text(document: &[u8]) -> String {
    let doc = Doc::new();
    if !document.is_empty() {
        let update = yrs::Update::decode_v1(document).unwrap();
        doc.transact_mut().apply_update(update).unwrap();
    }
    let root = doc.get_or_insert_xml_fragment("default");
    root.get_string(&doc.transact())
}

#[test]
fn follow_re_creates_the_rich_text_document_of_the_edge_it_replaces() {
    let db = now(Db::open(OpenOptions::new(&lock()).in_memory())).unwrap();
    let personal = now(db.spaces().create()).unwrap();
    let shared = now(db.spaces().create()).unwrap();
    let other = now(db.spaces().create()).unwrap();
    let p = now(shared.create("projects", [("name", Value::from("p"))]))
        .unwrap()
        .ids[0];
    let a = now(personal.create("areas", [("name", Value::from("a"))]))
        .unwrap()
        .ids[0];
    let e = now(personal.create(
        "projectAreas",
        [
            ("project", Value::from(Reference::new(shared.id(), p))),
            ("area", Value::from(Reference::new(personal.id(), a))),
        ],
    ))
    .unwrap()
    .ids[0];
    let opened = rich_text::open(&mut db.lock(), personal.id(), "projectAreas", e, "body").unwrap();
    let lease = opened.binding.lease;
    let doc = Doc::with_options(Options {
        client_id: ClientID::new(lease.client),
        ..Options::default()
    });
    let root = doc.get_or_insert_xml_fragment("default");
    {
        let mut txn = doc.transact_mut();
        let paragraph = root.insert(&mut txn, 0, XmlElementPrelim::empty("paragraph"));
        paragraph.insert(&mut txn, 0, XmlTextPrelim::new("Filed for review"));
    }
    let update = RichTextUpdate {
        update: doc
            .transact()
            .encode_state_as_update_v1(&Default::default()),
        client: lease.client,
        nonce: lease.nonce,
    };
    now(personal.update("projectAreas", e, [("body", update.value())])).unwrap();
    let before = rich_text::document(&db.lock(), personal.id(), "projectAreas", e, "body").unwrap();
    let project = now(shared.get("projects", p)).unwrap().unwrap();
    now(shared.move_objects(&[project], &other)).unwrap();

    let stale = now(personal.references().through_traces()).unwrap();
    let written = now(personal.references().follow(&stale)).unwrap();

    let after = rich_text::document(
        &db.lock(),
        personal.id(),
        "projectAreas",
        written.ids[0],
        "body",
    )
    .unwrap();
    assert!(text(&before).contains("Filed for review"));
    assert_eq!(text(&after), text(&before));
}
