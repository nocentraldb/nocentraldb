//! Whether two rich-text documents read the same (NOC-581), whatever their
//! item ids and authors: a move back writes no update for a field whose
//! document reads as when the object moved. Every element's tag,
//! attribute and child, every text with its marks and their attributes
//! count, a node TipTap does not know too; what Yrs does not give as a
//! plain value is unsure.
#![cfg(ncdb_rich_text)]

mod rich_text_support;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::rich_text::same::{Same, same};
use yrs::types::xml::{XmlElementPrelim, XmlFragment, XmlIn, XmlTextPrelim};
use yrs::{Any, Doc, Map, MapPrelim, ReadTxn, StateVector, Transact, Xml};

use rich_text_support::{ROOT, add_block, bold, delete_text, doc, link, mark, type_text};

fn state(doc: &Doc) -> Vec<u8> {
    doc.transact()
        .encode_state_as_update_v1(&StateVector::default())
}

/// A document with one paragraph `text`, written by `client`.
fn paragraph(client: u64, text: &str) -> Doc {
    let d = doc(client);
    add_block(&d, "paragraph", text);
    d
}

#[test]
fn the_same_text_written_by_others_in_other_steps_reads_the_same() {
    let a = paragraph(1, "hello world");
    let b = paragraph(2, "hello");
    type_text(&b, 0, 5, " there world");
    delete_text(&b, 0, 5, 6);
    assert_eq!(same(&state(&a), &state(&b)), Same::Same);
}

#[test]
fn two_fields_nobody_wrote_read_the_same_and_a_written_one_differs() {
    assert_eq!(same(&[], &[]), Same::Same);
    assert_eq!(same(&[], &state(&paragraph(1, "x"))), Same::Different);
}

#[test]
fn other_text_reads_differently() {
    let a = paragraph(1, "hello world");
    let b = paragraph(1, "hello World");
    assert_eq!(same(&state(&a), &state(&b)), Same::Different);
}

#[test]
fn a_mark_more_reads_differently_and_split_runs_read_the_same() {
    let a = paragraph(1, "hello world");
    let b = paragraph(2, "hello world");
    bold(&b, 0, 0, 5);
    assert_eq!(same(&state(&a), &state(&b)), Same::Different);
    // The same bold, written in two steps.
    let c = paragraph(3, "hello world");
    bold(&c, 0, 0, 2);
    bold(&c, 0, 2, 3);
    assert_eq!(same(&state(&b), &state(&c)), Same::Same);
}

#[test]
fn a_marks_attribute_reads_differently() {
    let a = paragraph(1, "a link");
    mark(&a, 0, 2, 4, "link", link("https://one.example"));
    let b = paragraph(2, "a link");
    mark(&b, 0, 2, 4, "link", link("https://two.example"));
    assert_eq!(same(&state(&a), &state(&b)), Same::Different);
}

/// A document with one element `tag` holding `attributes` and the text `text`.
fn element(client: u64, tag: &str, attributes: &[(&str, Any)], text: &str) -> Doc {
    let d = doc(client);
    let root = d.get_or_insert_xml_fragment(ROOT);
    let mut txn = d.transact_mut();
    let node = root.insert(
        &mut txn,
        0,
        XmlElementPrelim::new(tag, [XmlIn::from(XmlTextPrelim::new(text))]),
    );
    for (name, value) in attributes {
        node.insert_attribute(&mut txn, *name, value.clone());
    }
    drop(txn);
    d
}

#[test]
fn an_elements_attribute_or_tag_reads_differently() {
    let two = element(1, "heading", &[("level", Any::from(2))], "Title");
    let three = element(2, "heading", &[("level", Any::from(3))], "Title");
    let again = element(3, "heading", &[("level", Any::from(2))], "Title");
    let paragraph = element(4, "paragraph", &[], "Title");
    assert_eq!(same(&state(&two), &state(&three)), Same::Different);
    assert_eq!(same(&state(&two), &state(&again)), Same::Same);
    assert_eq!(same(&state(&two), &state(&paragraph)), Same::Different);
}

#[test]
fn a_node_tiptap_does_not_know_compares_as_any_node() {
    let mention = |client, id: &str| element(client, "mention", &[("id", Any::from(id))], "@ana");
    assert_eq!(
        same(&state(&mention(1, "a")), &state(&mention(2, "a"))),
        Same::Same
    );
    assert_eq!(
        same(&state(&mention(1, "a")), &state(&mention(2, "b"))),
        Same::Different
    );
}

#[test]
fn a_root_besides_default_is_unsure() {
    let a = paragraph(1, "hello");
    let b = paragraph(2, "hello");
    let other = b.get_or_insert_map("other");
    other.insert(&mut b.transact_mut(), "key", "value");
    assert_eq!(same(&state(&a), &state(&b)), Same::Unsure);
}

#[test]
fn an_attribute_that_is_a_shared_type_is_unsure() {
    let a = element(1, "paragraph", &[], "x");
    let b = doc(2);
    let root = b.get_or_insert_xml_fragment(ROOT);
    {
        let mut txn = b.transact_mut();
        let node = root.insert(
            &mut txn,
            0,
            XmlElementPrelim::new("paragraph", [XmlIn::from(XmlTextPrelim::new("x"))]),
        );
        node.insert_attribute(&mut txn, "data", MapPrelim::from([("k", Any::from(1))]));
    }
    assert_eq!(same(&state(&a), &state(&b)), Same::Unsure);
}

#[test]
fn a_document_yrs_refuses_is_unsure() {
    assert_eq!(same(b"garbled", &state(&paragraph(1, "x"))), Same::Unsure);
}

#[test]
fn a_document_with_a_missing_part_of_its_past_is_unsure_on_either_side() {
    // Only the second of two updates: Yrs holds it pending, and the tree
    // reads empty, as a field nobody wrote does.
    let d = doc(1);
    add_block(&d, "paragraph", "hello");
    let second = type_text(&d, 0, 5, " world");
    assert_eq!(same(&second, &[]), Same::Unsure);
    assert_eq!(same(&[], &second), Same::Unsure);
    assert_eq!(same(&second, &state(&d)), Same::Unsure);
}
