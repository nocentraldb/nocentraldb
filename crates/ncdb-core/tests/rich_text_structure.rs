//! The core's structure check (RFC 0013, "Folding"): an update read against
//! the field's document as the fold holds it at the update's place in stamp
//! order. It refuses an update that names something the document does not
//! hold yet, so that nothing waits as pending, and one that names its
//! places in a way no writer of Yjs updates does, so that every reader of
//! the document places each item alike. An update it refuses parks as
//! "malformed arguments".
#![cfg(ncdb_rich_text)]

mod rich_text_support;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::rich_text::update::fits;
use rich_text_support::{Bytes, add_block, delete_block, doc, state, type_text};

/// The writer of the base document.
const BASE: u64 = 7;
/// The writer of the update checked against it.
const OTHER: u64 = 9;

/// Three paragraphs, "abc", "def" and "ghi", of client 7, the second
/// deleted: 7:0 to 7:4 are the first (element, text, three characters),
/// 7:5 to 7:9 the second, 7:10 to 7:14 the third.
fn base() -> Vec<u8> {
    let d = doc(BASE);
    add_block(&d, "paragraph", "abc");
    add_block(&d, "paragraph", "def");
    add_block(&d, "paragraph", "ghi");
    delete_block(&d, 1);
    state(&d)
}

/// An update of one string item of client 9 at `clock`, with the origins
/// given, and the delete set `deletes` (client, clock, length).
fn item(
    clock: u64,
    origin: Option<(u64, u64)>,
    right: Option<(u64, u64)>,
    deletes: &[(u64, u64, u64)],
) -> Vec<u8> {
    let info = 4 | if origin.is_some() { 0x80 } else { 0 } | if right.is_some() { 0x40 } else { 0 };
    let mut b = Bytes::default()
        .uint(1)
        .uint(1)
        .uint(OTHER)
        .uint(clock)
        .byte(info);
    for (client, clock) in [origin, right].into_iter().flatten() {
        b = b.uint(client).uint(clock);
    }
    b = b.string("x");
    with_deletes(b, deletes)
}

/// An update of one string item of client 9 at clock 0 whose parent is
/// named by the id `parent`, without origins.
fn child_of(parent: (u64, u64)) -> Vec<u8> {
    let b = Bytes::default()
        .uint(1)
        .uint(1)
        .uint(OTHER)
        .uint(0)
        .byte(4)
        .uint(0)
        .uint(parent.0)
        .uint(parent.1)
        .string("x");
    with_deletes(b, &[])
}

fn with_deletes(b: Bytes, deletes: &[(u64, u64, u64)]) -> Vec<u8> {
    let mut b = b.uint(deletes.len() as u64);
    for (client, clock, len) in deletes {
        b = b.uint(*client).uint(1).uint(*clock).uint(*len);
    }
    b.0
}

#[test]
fn an_edit_a_writer_makes_on_the_document_fits() {
    let d = doc(BASE);
    add_block(&d, "paragraph", "abc");
    let before = state(&d);
    let typed = type_text(&d, 0, 1, "zz");
    assert!(fits(&before, &typed));
    assert!(fits(
        &base(),
        &item(0, Some((BASE, 2)), Some((BASE, 3)), &[])
    ));
}

#[test]
fn an_item_placed_between_two_parents_is_refused() {
    // Its origin is in the first paragraph, its right origin in the third.
    assert!(!fits(
        &base(),
        &item(0, Some((BASE, 2)), Some((BASE, 12)), &[])
    ));
}

#[test]
fn an_item_placed_between_a_deleted_paragraph_and_a_live_one_is_refused() {
    // Its origin is in the deleted paragraph, its right origin live.
    assert!(!fits(
        &base(),
        &item(0, Some((BASE, 7)), Some((BASE, 3)), &[])
    ));
}

#[test]
fn an_item_placed_inside_a_deleted_paragraph_fits() {
    // As when a writer types into a paragraph another deleted meanwhile.
    assert!(fits(
        &base(),
        &item(0, Some((BASE, 7)), Some((BASE, 8)), &[])
    ));
}

#[test]
fn a_parent_named_by_an_id_that_holds_text_is_refused() {
    assert!(!fits(&base(), &child_of((BASE, 3))));
    // The first paragraph's text, a type, is a parent.
    assert!(fits(&base(), &child_of((BASE, 1))));
}

#[test]
fn an_update_that_names_an_id_the_document_does_not_hold_is_refused() {
    assert!(!fits(&base(), &item(0, Some((BASE, 40)), None, &[])));
    assert!(!fits(&base(), &item(0, Some((5, 0)), None, &[])));
    assert!(!fits(&base(), &child_of((5, 0))));
}

#[test]
fn an_update_that_leaves_a_gap_in_its_clocks_is_refused() {
    // Client 9 holds nothing yet, so its first clock is 0.
    assert!(!fits(&base(), &item(3, Some((BASE, 2)), None, &[])));
    assert!(fits(&base(), &item(0, Some((BASE, 2)), None, &[])));
}

#[test]
fn an_update_that_deletes_an_id_nobody_holds_is_refused() {
    assert!(!fits(
        &base(),
        &item(0, Some((BASE, 2)), None, &[(BASE, 20, 1)])
    ));
    assert!(!fits(
        &base(),
        &item(0, Some((BASE, 2)), None, &[(OTHER, 1, 1)])
    ));
    // Its own item, and the document's, it may delete.
    assert!(fits(
        &base(),
        &item(0, Some((BASE, 2)), None, &[(OTHER, 0, 1), (BASE, 3, 1)])
    ));
}

#[test]
fn the_check_reads_the_empty_field_as_a_document_that_holds_nothing() {
    let d = doc(BASE);
    let first = add_block(&d, "paragraph", "abc");
    assert!(fits(&[], &first));
    assert!(!fits(&[], &item(0, Some((BASE, 2)), None, &[])));
}

#[test]
fn an_item_whose_origins_are_not_in_order_is_refused() {
    // Both origins the same character, or the right one before the left
    // one within the first paragraph's "abc".
    assert!(!fits(
        &base(),
        &item(0, Some((BASE, 3)), Some((BASE, 3)), &[])
    ));
    assert!(!fits(
        &base(),
        &item(0, Some((BASE, 4)), Some((BASE, 2)), &[])
    ));
    assert!(fits(
        &base(),
        &item(0, Some((BASE, 2)), Some((BASE, 4)), &[])
    ));
}
