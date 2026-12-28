//! Anchored edits on a body that holds a table (NOC-1052): a table is no
//! tag the quote falls inside (NOC-614, Q1 A) when the quote's ends sit in
//! cell text or outside the table, so a quote inside one cell, a quote in
//! a block next to the table and a quote of the whole document resolve.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::rich_text::anchor::Error;

use crate::doc::{N, el, p, t};
use crate::support::{Field, edited, replace};

fn cell(kind: &'static str, text: &str) -> N {
    el(kind, &[], vec![p(vec![t(text)])])
}

fn table() -> Field {
    Field::new(vec![p(vec![t("Before.")]), names(), p(vec![t("After.")])])
}

fn names() -> N {
    el(
        "table",
        &[],
        vec![
            el(
                "tableRow",
                &[],
                vec![cell("tableHeader", "Name"), cell("tableHeader", "Note")],
            ),
            el(
                "tableRow",
                &[],
                vec![cell("tableCell", "Ada"), cell("tableCell", "First")],
            ),
        ],
    )
}

const MARKDOWN: &str = "Before.\n\n| Name | Note |\n| --- | --- |\n| Ada | First |\n\nAfter.";

#[test]
fn the_table_reads_as_the_markdown_the_agent_quotes() {
    assert_eq!(table().markdown(), MARKDOWN);
}

#[test]
fn a_quote_inside_one_cell_is_edited() {
    let mut field = table();
    assert_eq!(
        edited(&mut field, &[replace("First", "Second")]),
        Ok("Before.\n\n| Name | Note |\n| --- | --- |\n| Ada | Second |\n\nAfter.".to_owned())
    );
}

#[test]
fn a_quote_in_a_block_next_to_the_table_is_edited() {
    let mut field = table();
    assert_eq!(
        edited(&mut field, &[replace("After.", "Later.")]),
        Ok("Before.\n\n| Name | Note |\n| --- | --- |\n| Ada | First |\n\nLater.".to_owned())
    );
}

#[test]
fn the_whole_document_quoted_is_replaced() {
    let mut field = table();
    let replacement = "Before.\n\n| Name | Note |\n| --- | --- |\n| Ada | Second |\n\nAfter.";
    assert_eq!(
        edited(&mut field, &[replace(MARKDOWN, replacement)]),
        Ok(replacement.to_owned())
    );
}

#[test]
fn a_quote_of_the_whole_table_is_edited() {
    let mut field = table();
    assert_eq!(
        edited(
            &mut field,
            &[replace(
                "| Name | Note |\n| --- | --- |\n| Ada | First |",
                "| Name | Note |\n| --- | --- |\n| Ada | Second |"
            )]
        ),
        Ok("Before.\n\n| Name | Note |\n| --- | --- |\n| Ada | Second |\n\nAfter.".to_owned())
    );
}

#[test]
fn the_whole_document_quoted_when_it_ends_with_the_table_is_replaced() {
    let mut field = Field::new(vec![p(vec![t("Before.")]), names()]);
    let markdown = "Before.\n\n| Name | Note |\n| --- | --- |\n| Ada | First |";
    assert_eq!(field.markdown(), markdown);
    let replacement = "Before.\n\n| Name | Note |\n| --- | --- |\n| Ada | Second |";
    assert_eq!(
        edited(&mut field, &[replace(markdown, replacement)]),
        Ok(replacement.to_owned())
    );
}

#[test]
fn a_document_that_is_only_a_table_is_replaced_whole_from_markdown() {
    let markdown = "| Name | Note |\n| --- | --- |\n| Ada | First |";
    let mut field = Field::from_markdown(markdown);
    let replacement = "| Name | Note |\n| --- | --- |\n| Ada | Second |";
    assert_eq!(
        edited(&mut field, &[replace(markdown, replacement)]),
        Ok(replacement.to_owned())
    );
}

#[test]
fn a_row_quoted_with_its_pipes_is_edited() {
    let mut field = table();
    assert_eq!(
        edited(
            &mut field,
            &[replace("| Ada | First |", "| Ada | Second |")]
        ),
        Ok("Before.\n\n| Name | Note |\n| --- | --- |\n| Ada | Second |\n\nAfter.".to_owned())
    );
}

#[test]
fn a_cell_quoted_with_its_pipes_is_edited() {
    let mut field = table();
    assert_eq!(
        edited(&mut field, &[replace("| First |", "| Second |")]),
        Ok("Before.\n\n| Name | Note |\n| --- | --- |\n| Ada | Second |\n\nAfter.".to_owned())
    );
}

#[test]
fn the_header_row_quoted_is_edited() {
    let mut field = table();
    assert_eq!(
        edited(
            &mut field,
            &[replace("| Name | Note |", "| Name | Remark |")]
        ),
        Ok("Before.\n\n| Name | Remark |\n| --- | --- |\n| Ada | First |\n\nAfter.".to_owned())
    );
}

#[test]
fn a_quote_that_ends_inside_the_delimiter_row_stays_inside_markup() {
    let mut field = table();
    assert_eq!(
        edited(&mut field, &[replace("Note |\n| ---", "Remark |\n| ---")]),
        Err(Error::AnchorInsideMarkup { edit: 0 })
    );
}
