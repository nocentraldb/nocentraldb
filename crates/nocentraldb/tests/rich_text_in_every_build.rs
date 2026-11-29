//! Rich text in every build of the Rust SDK, a build from crates.io
//! included (NOC-640; Carsten, 2026-11-29, NOC-628, A): an app writes a
//! first document with `RichText::from_markdown`, reads it back as
//! Markdown, edits it as an agent with `RichTextEdit`, and names the
//! temporary rule's error `ErrorCode::RichTextOtherAccount`. This test
//! carries no cfg of its own, so it compiles and runs as an app's build
//! does.

mod support;

use nocentraldb::{Db, ErrorCode, OpenOptions, RichText, RichTextEdit, Value};
use support::{LOCK, now};

/// The test lock, with a rich-text `body` on tasks.
fn lock() -> String {
    let title = r#""title": { "rule": 1, "since": 1, "type": "ncdb/string" },"#;
    LOCK.replacen(
        title,
        &format!(r#"{title} "body": {{ "rule": 1, "since": 3, "type": "ncdb/richText" }},"#),
        1,
    )
}

#[test]
fn an_app_writes_reads_and_edits_rich_text() {
    let db = now(Db::open(OpenOptions::new(&lock()).in_memory())).unwrap();
    let project = now(db.spaces().create()).unwrap();
    let written = now(project.write(|tx| {
        tx.create(
            "tasks",
            [
                ("title", Value::from("Plan")),
                ("body", RichText::from_markdown("Ask about it.")),
            ],
        )?;
        Ok(())
    }))
    .unwrap();
    let task = written.ids[0];

    let reading = now(project.read_rich_text("tasks", task, "body")).unwrap();
    assert_eq!(reading.markdown(), "Ask about it.");

    now(project.write(|tx| {
        tx.update(
            "tasks",
            task,
            [(
                "body",
                RichTextEdit::at(reading.version())
                    .replace("about it", "about the plan")
                    .into(),
            )],
        )?;
        Ok(())
    }))
    .unwrap();
    let body = now(project.get("tasks", task))
        .unwrap()
        .expect("the task")
        .get::<RichText>("body")
        .unwrap()
        .expect("the body");
    assert_eq!(body.markdown(), "Ask about the plan.");
}

#[test]
fn the_temporary_rule_has_its_error_code_in_every_build() {
    assert_eq!(
        format!("{:?}", ErrorCode::RichTextOtherAccount),
        "RichTextOtherAccount"
    );
}
