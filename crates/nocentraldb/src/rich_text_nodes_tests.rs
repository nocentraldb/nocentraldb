//! A node the field's vocabulary declares, written as its tag through the
//! Rust SDK (RFC 0013, "The first content" and "Parts outside the
//! vocabulary"; NOC-902, NOC-903): an empty block tag `<name></name>` is
//! written as that node by `RichText::from_markdown` and by an anchored
//! edit, when the vocabulary of the field in the lock declares the name.
//! An undeclared name is refused with `InvalidValue` in a first document
//! and `EditNotSupported` in an edit.

use ncdb_plugin::Data;

use crate::error::ErrorCode;
use crate::id::ObjectId;
use crate::rich_text_field_tests::{lock, now};
use crate::space::Space;
use crate::value::Value;
use crate::{Db, OpenOptions, RichText, RichTextEdit};

const RULES: &str = "<ownerRules></ownerRules>";

/// The test lock whose `body` declares `ownerRules` in its vocabulary,
/// with a second rich-text field, `notes`, that declares none.
fn declaring() -> String {
    let body = r#""body": { "rule": 1, "since": 3, "type": "ncdb/richText" },"#;
    lock().replacen(
        body,
        r#""body": { "rule": 1, "since": 3, "type": "ncdb/richText", "vocabulary": { "marks": ["bold"], "nodes": ["ownerRules", "paragraph"] } }, "notes": { "rule": 1, "since": 3, "type": "ncdb/richText" },"#,
        1,
    )
}

fn space() -> (Db, Space) {
    let db = now(Db::open(OpenOptions::new(&declaring()).in_memory())).unwrap();
    let space = now(db.spaces().create()).unwrap();
    (db, space)
}

fn create(space: &Space, field: &str, markdown: &str) -> Result<ObjectId, crate::Error> {
    now(space.create("tasks", [(field, RichText::from_markdown(markdown))])).map(|w| w.ids[0])
}

fn read(space: &Space, task: ObjectId) -> RichText {
    now(space.get("tasks", task))
        .unwrap()
        .expect("the task")
        .get::<RichText>("body")
        .unwrap()
        .expect("a document")
}

/// How many nodes named `name` the tree holds.
fn count(data: &Data, name: &str) -> usize {
    match data {
        Data::Map(map) => {
            let own = matches!(map.get("type"), Some(Data::Text(t)) if t == name) as usize;
            own + map.values().map(|v| count(v, name)).sum::<usize>()
        }
        Data::Array(items) => items.iter().map(|v| count(v, name)).sum(),
        _ => 0,
    }
}

fn edit(space: &Space, task: ObjectId, quote: &str, replacement: &str) -> Result<(), crate::Error> {
    let body = now(space.read_rich_text("tasks", task, "body")).unwrap();
    let edit = RichTextEdit::at(body.version()).replace(quote, replacement);
    now(space.update("tasks", task, [("body", Value::from(edit))])).map(|_| ())
}

#[test]
fn a_first_document_writes_a_declared_tag_as_its_node_and_reads_it_back() {
    let (_db, space) = space();
    let markdown = format!("Intro.\n\n{RULES}\n\nOutro.");
    let task = create(&space, "body", &markdown).unwrap();
    let body = read(&space, task);
    assert_eq!(body.markdown(), markdown);
    assert_eq!(count(body.tree(), "ownerRules"), 1);
}

#[test]
fn a_first_document_refuses_a_tag_its_field_does_not_declare() {
    let (_db, space) = space();
    let refused = create(&space, "notes", RULES).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
    let refused = create(&space, "body", "<callout></callout>").unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
    let refused = create(&space, "body", &format!("Intro {RULES} here.")).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
}

#[test]
fn an_edit_adds_moves_and_drops_a_declared_tag() {
    let (_db, space) = space();
    let task = create(&space, "body", "Intro.\n\nMiddle.\n\nOutro.").unwrap();
    edit(&space, task, "Intro.", &format!("Intro.\n\n{RULES}")).unwrap();
    assert_eq!(
        read(&space, task).markdown(),
        format!("Intro.\n\n{RULES}\n\nMiddle.\n\nOutro.")
    );
    edit(
        &space,
        task,
        &format!("Intro.\n\n{RULES}\n\nMiddle.\n\nOutro."),
        &format!("Intro.\n\nMiddle.\n\n{RULES}\n\nOutro."),
    )
    .unwrap();
    assert_eq!(
        read(&space, task).markdown(),
        format!("Intro.\n\nMiddle.\n\n{RULES}\n\nOutro.")
    );
    edit(
        &space,
        task,
        &format!("Middle.\n\n{RULES}\n\nOutro."),
        "Middle.\n\nOutro.",
    )
    .unwrap();
    let body = read(&space, task);
    assert_eq!(body.markdown(), "Intro.\n\nMiddle.\n\nOutro.");
    assert_eq!(count(body.tree(), "ownerRules"), 0);
}

#[test]
fn an_edit_refuses_a_tag_its_field_does_not_declare() {
    let (_db, space) = space();
    let task = create(&space, "body", "Intro.").unwrap();
    let refused = edit(&space, task, "Intro.", "Intro.\n\n<callout></callout>").unwrap_err();
    assert_eq!(refused.code(), ErrorCode::EditNotSupported);
    let refused = edit(&space, task, "Intro.", &format!("Intro {RULES}.")).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::EditNotSupported);
    assert_eq!(read(&space, task).markdown(), "Intro.");
}
