//! A file embedded in rich text (RFC 0022, "Images in rich text"; RFC 0013;
//! NOC-853, part 3): an inline node named `ncFile` whose attributes
//! `space`, `id` and `field` name an object and its file field, and `alt`
//! the text for a reader who cannot see it. It reads as
//! `![alt](ncdb:<space id>/<object id>/<field>)` in Markdown, for an image
//! and for any other file alike, and a first document writes that image
//! form back as the node. An image with any other destination stays
//! refused, and a node without the three names reads as a tag.
#![cfg(ncdb_rich_text)]

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

#[path = "rich_text_support/mod.rs"]
mod rich_text_support;

#[path = "rich_text_read/doc.rs"]
#[allow(dead_code)]
mod doc;

use std::collections::BTreeSet;

use ncdb_core::rich_text::anchor::from_markdown_with as from_markdown;
use ncdb_core::rich_text::read::{markdown, tree};

use doc::{N, el, p, s, t};
use rich_text_support::harness::client;

const SPACE: &str = "0123456789abcdef0123456789abcdef";
const ID: &str = "fedcba9876543210fedcba9876543210";

fn file(alt: &str) -> N {
    el(
        "ncFile",
        &[
            ("space", s(SPACE)),
            ("id", s(ID)),
            ("field", s("original")),
            ("alt", s(alt)),
        ],
        vec![],
    )
}

fn first(markdown: &str) -> Option<Vec<u8>> {
    from_markdown(markdown, &BTreeSet::new(), client(0))
}

/// Renders `nodes`, writes the Markdown back as a first document, and
/// checks that it holds the same nodes; the Markdown.
fn round_trip(nodes: Vec<N>) -> String {
    let rendered = doc::state(nodes);
    let read = markdown(&rendered);
    let written = first(&read).unwrap_or_else(|| panic!("refused: {read}"));
    let state = doc::fold(&[written]);
    assert_eq!(tree(&state), tree(&rendered), "{read}");
    assert_eq!(markdown(&state), read);
    read
}

#[test]
fn a_file_reads_as_an_image_of_its_object_and_field_and_writes_back() {
    let read = round_trip(vec![p(vec![
        t("The plan: "),
        file("Whiteboard, März"),
        t("."),
    ])]);
    assert_eq!(
        read,
        format!("The plan: ![Whiteboard, März](ncdb:{SPACE}/{ID}/original).")
    );
}

#[test]
fn an_alt_text_with_markdown_s_punctuation_and_an_empty_one_write_back() {
    round_trip(vec![p(vec![file(r"a]b*c_d`e\f<g>[h](i)")])]);
    let read = round_trip(vec![p(vec![file("")])]);
    assert_eq!(read, format!("![](ncdb:{SPACE}/{ID}/original)"));
}

#[test]
fn a_file_alone_in_a_paragraph_and_beside_a_mention_write_back() {
    let mention = el("mention", &[("space", s(SPACE)), ("id", s(ID))], vec![]);
    round_trip(vec![
        p(vec![file("one")]),
        p(vec![mention, t(" sent "), file("two")]),
    ]);
}

#[test]
fn an_image_that_names_no_object_field_stays_refused() {
    for refused in [
        "![x](https://example.com/plan.png)".to_owned(),
        format!("![x](ncdb:{SPACE}/{ID})"),
        format!("![x](ncdb:{SPACE}/{ID}/)"),
        format!("![x](ncdb:{SPACE}/{ID}/original/more)"),
        format!("![x](ncdb:{SPACE}/{ID}/or-iginal)"),
        format!("![x](ncdb:{SPACE}/nope/original)"),
        format!("![*x*](ncdb:{SPACE}/{ID}/original)"),
    ] {
        assert!(first(&refused).is_none(), "{refused}");
    }
}

#[test]
fn a_file_node_without_its_names_reads_as_a_tag() {
    let state = doc::state(vec![p(vec![el(
        "ncFile",
        &[("space", s(SPACE)), ("id", s(ID))],
        vec![],
    )])]);
    let read = markdown(&state);
    assert!(read.starts_with("<ncFile"), "{read}");
}

#[test]
fn a_line_break_in_an_alt_text_writes_as_a_space_and_keeps_the_paragraph_whole() {
    let state = doc::state(vec![p(vec![
        t("Plan: "),
        file("line one\n\nline two\r\nend"),
    ])]);
    let read = markdown(&state);
    assert_eq!(
        read,
        format!("Plan: ![line one  line two  end](ncdb:{SPACE}/{ID}/original)")
    );
    let written = first(&read).unwrap_or_else(|| panic!("refused: {read}"));
    let state = doc::fold(&[written]);
    assert_eq!(
        markdown(&state),
        read,
        "the space reads back as the alt text, in one paragraph"
    );
}

#[test]
fn a_title_is_dropped_as_a_link_s_title_is() {
    let markdown_in = format!("![Plan](ncdb:{SPACE}/{ID}/original \"The plan\")");
    let written = first(&markdown_in).expect("written as the embed");
    let state = doc::fold(&[written]);
    assert_eq!(tree(&state), tree(&doc::state(vec![p(vec![file("Plan")])])));
    let link = "[Plan](https://example.com \"The plan\")";
    let written = first(link).expect("a link");
    assert!(
        !markdown(&doc::fold(&[written])).contains("The plan"),
        "a link drops its title too"
    );
}
