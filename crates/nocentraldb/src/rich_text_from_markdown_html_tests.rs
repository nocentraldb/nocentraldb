//! A first document whose Markdown holds HTML the core does not write
//! (NOC-588) is refused with `InvalidValue`, and the refusal names what
//! does not fit and the line it starts on (NOC-1053): an HTML comment or
//! an HTML tag. Other Markdown the core does not write keeps the refusal
//! without a reason.

use crate::error::ErrorCode;
use crate::rich_text_field_tests::{now, space};
use crate::space::Space;
use crate::value::Value;
use crate::{Error, RichText};

fn refused(space: &Space, markdown: &str) -> Error {
    let error = now(space.create(
        "tasks",
        [
            ("title", Value::from("a")),
            ("body", RichText::from_markdown(markdown)),
        ],
    ))
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::InvalidValue, "{markdown:?}");
    error
}

const FIELD: &str = "the value does not fit the field body of tasks";

#[test]
fn an_html_comment_at_the_start_is_named_with_its_line() {
    let (_db, space) = space();
    let error = refused(&space, "<!-- generated, do not edit -->\n# A\n\nText.\n");
    assert!(
        error.to_string().contains(&format!(
            "{FIELD}: HTML is not written (an HTML comment at line 1)"
        )),
        "{error}"
    );
}

#[test]
fn an_html_comment_between_blocks_is_named_with_its_line() {
    let (_db, space) = space();
    let error = refused(&space, "# A\n\n<!-- note -->\n\nText.\n");
    assert!(
        error.to_string().contains(&format!(
            "{FIELD}: HTML is not written (an HTML comment at line 3)"
        )),
        "{error}"
    );
}

#[test]
fn an_html_comment_inside_a_paragraph_is_named_with_its_line() {
    let (_db, space) = space();
    let error = refused(&space, "# A\n\nText <!-- note --> more.");
    assert!(
        error.to_string().contains(&format!(
            "{FIELD}: HTML is not written (an HTML comment at line 3)"
        )),
        "{error}"
    );
}

#[test]
fn an_html_tag_is_named_with_its_line() {
    let (_db, space) = space();
    let error = refused(&space, "# A\n\nIntro.\n\n<div>x</div>");
    assert!(
        error.to_string().contains(&format!(
            "{FIELD}: HTML is not written (an HTML tag at line 5)"
        )),
        "{error}"
    );
    let error = refused(&space, "a <b>x</b>");
    assert!(
        error.to_string().contains(&format!(
            "{FIELD}: HTML is not written (an HTML tag at line 1)"
        )),
        "{error}"
    );
}

#[test]
fn markdown_without_html_the_core_does_not_write_keeps_the_refusal_without_a_reason() {
    let (_db, space) = space();
    let error = refused(&space, "![alt](https://example.com/a.png)");
    assert!(error.to_string().contains(FIELD), "{error}");
    assert!(!error.to_string().contains("HTML"), "{error}");
}
