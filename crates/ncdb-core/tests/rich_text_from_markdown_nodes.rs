//! A first document with a node the field's vocabulary declares (RFC 0013,
//! "The first content"; NOC-902, NOC-903): an empty block tag in the form
//! the rendering writes for a node without content or attributes,
//! `<name></name>`, is written as that node where a block may stand, when
//! the vocabulary declares its name. Any other tag stays refused.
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

/// A vocabulary that declares `names`.
fn declares(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// Renders `nodes`, writes the Markdown back as a first document with the
/// vocabulary `names`, and checks that the document holds the same nodes;
/// the Markdown.
fn round_trip(nodes: Vec<N>, names: &[&str]) -> String {
    let rendered = doc::state(nodes);
    let read = markdown(&rendered);
    let written = from_markdown(&read, &declares(names), client(0))
        .unwrap_or_else(|| panic!("refused: {read}"));
    let state = doc::fold(&[written]);
    assert_eq!(tree(&state), tree(&rendered), "{read}");
    assert_eq!(markdown(&state), read);
    read
}

#[test]
fn a_declared_empty_block_between_paragraphs_reads_back_as_its_node() {
    let read = round_trip(
        vec![
            p(vec![t("Before.")]),
            el("ownerRules", &[], vec![]),
            p(vec![t("After.")]),
        ],
        &["ownerRules"],
    );
    assert_eq!(read, "Before.\n\n<ownerRules></ownerRules>\n\nAfter.");
}

#[test]
fn a_declared_empty_block_alone_reads_back_as_its_node() {
    round_trip(vec![el("ownerRules", &[], vec![])], &["ownerRules"]);
}

#[test]
fn a_declared_empty_block_whose_name_is_an_html_block_reads_back_as_its_node() {
    // `section` opens an HTML block in CommonMark, `ownerRules` does not:
    // both forms read as the node.
    round_trip(
        vec![p(vec![t("Before.")]), el("section", &[], vec![])],
        &["section"],
    );
}

#[test]
fn a_declared_empty_block_in_a_quote_and_a_list_item_reads_back_as_its_node() {
    round_trip(
        vec![el(
            "blockquote",
            &[],
            vec![p(vec![t("Quoted.")]), el("ownerRules", &[], vec![])],
        )],
        &["ownerRules"],
    );
    round_trip(
        vec![el(
            "bulletList",
            &[],
            vec![el(
                "listItem",
                &[],
                vec![p(vec![t("Item.")]), el("ownerRules", &[], vec![])],
            )],
        )],
        &["ownerRules"],
    );
}

#[test]
fn a_tag_the_vocabulary_does_not_declare_is_refused() {
    let names = declares(&["ownerRules"]);
    assert_eq!(
        from_markdown("<callout></callout>", &names, client(0)),
        None
    );
    assert_eq!(
        from_markdown("<ownerRules></ownerRules>", &declares(&[]), client(0)),
        None
    );
}

#[test]
fn an_inline_tag_a_tag_with_attributes_or_content_and_other_html_are_refused() {
    let names = declares(&["ownerRules", "div"]);
    for markdown in [
        "Read <ownerRules></ownerRules> first.",
        "<ownerRules></ownerRules> first.",
        "# <ownerRules></ownerRules>",
        "| a |\n| --- |\n| <ownerRules></ownerRules> |",
        "<ownerRules tone=\"warn\"></ownerRules>",
        "<ownerRules>Careful.</ownerRules>",
        "<ownerRules>\n\nCareful.\n\n</ownerRules>",
        "<ownerRules>",
        "<ownerRules/>",
        "<ownerRules></ownerRules><ownerRules></ownerRules>",
        "<div>x</div>",
        "<OwnerRules></OwnerRules>",
    ] {
        assert_eq!(
            from_markdown(markdown, &names, client(0)),
            None,
            "{markdown}"
        );
    }
}

#[test]
fn a_declared_node_with_attributes_still_renders_as_a_tag_that_is_refused() {
    let rendered = doc::state(vec![el("ownerRules", &[("tone", s("warn"))], vec![])]);
    let read = markdown(&rendered);
    assert_eq!(read, "<ownerRules tone=\"warn\"></ownerRules>");
    assert_eq!(
        from_markdown(&read, &declares(&["ownerRules"]), client(0)),
        None
    );
}
