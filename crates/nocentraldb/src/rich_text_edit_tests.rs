//! An agent's anchored edits in the Rust SDK (RFC 0013, "An agent:
//! anchored edits" and "The Rust SDK"; NOC-464): `read_rich_text` reads a
//! field's Markdown with a version, and `RichTextEdit::at(version)` edits
//! it by quoting the Markdown read, written with `update`. The core looks
//! each quote up in the version and writes the smallest change under a
//! client id the SDK leases for the agent's edits of that field.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::ErrorCode;
use crate::id::ObjectId;
use crate::rich_text_field_tests::{lock, now};
use crate::space::Space;
use crate::value::Value;
use crate::{Db, OpenOptions, RichText, RichTextEdit};

/// Ten minutes, the time a version is held from its last use (Carsten,
/// 2026-11-27, NOC-566).
const TEN_MINUTES: u64 = 10 * 60 * 1000;

/// A database with the rich-text lock and a clock the test moves, and a
/// space of its own.
fn space() -> (Db, Space, Arc<AtomicU64>) {
    let db = now(Db::open(OpenOptions::new(&two_fields()).in_memory())).unwrap();
    let clock = Arc::new(AtomicU64::new(1_000_000));
    let read = clock.clone();
    db.lock().agent.clock = Arc::new(move || read.load(Ordering::SeqCst));
    let space = now(db.spaces().create()).unwrap();
    (db, space, clock)
}

/// The test lock with a second rich-text field on tasks, `notes`.
fn two_fields() -> String {
    let body = r#""body": { "rule": 1, "since": 3, "type": "ncdb/richText" },"#;
    lock().replacen(
        body,
        &format!(r#"{body} "notes": {{ "rule": 1, "since": 3, "type": "ncdb/richText" }},"#),
        1,
    )
}

fn task(space: &Space, markdown: &str) -> ObjectId {
    now(space.create("tasks", [("body", RichText::from_markdown(markdown))]))
        .unwrap()
        .ids[0]
}

fn markdown(space: &Space, task: ObjectId) -> String {
    now(space.get("tasks", task))
        .unwrap()
        .expect("the task")
        .get::<RichText>("body")
        .unwrap()
        .expect("a document")
        .markdown()
        .to_owned()
}

fn write(space: &Space, task: ObjectId, edit: RichTextEdit) -> Result<(), crate::Error> {
    now(space.update("tasks", task, [("body", Value::from(edit))])).map(|_| ())
}

#[test]
fn a_read_gives_the_markdown_and_a_version_and_prints_neither() {
    let (_db, space, _) = space();
    let task = task(&space, "We ship on **Friday**.");
    let one = now(space.read_rich_text("tasks", task, "body")).unwrap();
    let two = now(space.read_rich_text("tasks", task, "body")).unwrap();
    assert_eq!(one.markdown(), "We ship on **Friday**.");
    assert_ne!(one.version(), two.version());
    let printed = format!("{one:?} {:?}", one.version());
    assert!(!printed.contains("Friday"), "{printed}");
}

#[test]
fn a_replace_writes_the_replacement_where_the_quote_was() {
    let (_db, space, _) = space();
    let task = task(&space, "Intro.\n\nWe ship on **Friday**.\n\nOutro.");
    let body = now(space.read_rich_text("tasks", task, "body")).unwrap();
    write(
        &space,
        task,
        RichTextEdit::at(body.version())
            .replace(
                "We ship on **Friday**.",
                "We ship on **Monday**, after the review.",
            )
            .insert_after("Outro.", "A closing line."),
    )
    .unwrap();
    assert_eq!(
        markdown(&space, task),
        "Intro.\n\nWe ship on **Monday**, after the review.\n\nOutro.\n\nA closing line."
    );
}

#[test]
fn an_insert_after_a_quote_adds_its_blocks_after_the_top_level_block_that_holds_the_quotes_end() {
    // NOC-567, A: after the whole list, not after its item.
    let (_db, space, _) = space();
    let task = task(&space, "- one\n- two\n\nAfter.");
    let body = now(space.read_rich_text("tasks", task, "body")).unwrap();
    write(
        &space,
        task,
        RichTextEdit::at(body.version()).insert_after("one", "Added."),
    )
    .unwrap();
    assert_eq!(markdown(&space, task), "- one\n- two\n\nAdded.\n\nAfter.");
}

#[test]
fn an_append_adds_its_blocks_at_the_end() {
    let (_db, space, _) = space();
    let task = task(&space, "First.");
    let body = now(space.read_rich_text("tasks", task, "body")).unwrap();
    write(
        &space,
        task,
        RichTextEdit::at(body.version()).append("Last."),
    )
    .unwrap();
    assert_eq!(markdown(&space, task), "First.\n\nLast.");
}

#[test]
fn two_writes_with_one_version_each_see_the_ones_before() {
    let (_db, space, _) = space();
    let task = task(&space, "We ship on Friday.");
    let body = now(space.read_rich_text("tasks", task, "body")).unwrap();
    write(
        &space,
        task,
        RichTextEdit::at(body.version()).replace("Friday", "Monday"),
    )
    .unwrap();
    write(
        &space,
        task,
        RichTextEdit::at(body.version()).replace("Monday", "Tuesday"),
    )
    .unwrap();
    assert_eq!(markdown(&space, task), "We ship on Tuesday.");
}

#[test]
fn a_quote_that_does_not_occur_is_anchor_not_found_and_the_error_holds_no_text() {
    let (_db, space, _) = space();
    let task = task(&space, "We ship on Friday.");
    let body = now(space.read_rich_text("tasks", task, "body")).unwrap();
    let refused = write(
        &space,
        task,
        RichTextEdit::at(body.version()).replace("Saturday", "Sunday"),
    )
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::AnchorNotFound);
    let printed = format!("{refused} {refused:?}");
    assert!(!printed.contains("Saturday"), "{printed}");
    assert!(!printed.contains("Sunday"), "{printed}");
    assert_eq!(markdown(&space, task), "We ship on Friday.");
}

#[test]
fn a_quote_that_occurs_twice_is_anchor_ambiguous() {
    let (_db, space, _) = space();
    let task = task(&space, "Ship it.\n\nShip it.");
    let body = now(space.read_rich_text("tasks", task, "body")).unwrap();
    let refused = write(
        &space,
        task,
        RichTextEdit::at(body.version()).replace("Ship it.", "Done."),
    )
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::AnchorAmbiguous);
}

#[test]
fn a_quote_whose_end_falls_inside_markup_is_anchor_inside_markup() {
    // NOC-565, B: the quote occurs, but opens the bold without closing it.
    let (_db, space, _) = space();
    let task = task(&space, "We ship on **Friday**.");
    let body = now(space.read_rich_text("tasks", task, "body")).unwrap();
    let refused = write(
        &space,
        task,
        RichTextEdit::at(body.version()).replace("on **Fri", "on **Mon"),
    )
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::AnchorInsideMarkup);
}

#[test]
fn a_mention_in_the_middle_of_a_run_of_text_splits_it_when_the_rewritten_side_is_quoted() {
    // Carsten, 2026-11-30, NOC-614, Q3 B.
    let (_db, space, _) = space();
    let mention = "[@](ncdb:0123456789abcdef0123456789abcdef/fedcba9876543210fedcba9876543210)";
    let ask = task(&space, "Ask about it.");
    let body = now(space.read_rich_text("tasks", ask, "body")).unwrap();
    write(
        &space,
        ask,
        RichTextEdit::at(body.version()).replace("Ask about", format!("Ask {mention} about")),
    )
    .unwrap();
    assert_eq!(markdown(&space, ask), format!("Ask {mention} about it."));
}

#[test]
fn the_cases_noc_614_refuses_are_edit_not_supported() {
    let (_db, space, _) = space();
    let mention = "[@](ncdb:0123456789abcdef0123456789abcdef/fedcba9876543210fedcba9876543210)";
    // A replacement with HTML that is no tag kept from the quote.
    let plain = task(&space, "Plain.");
    let body = now(space.read_rich_text("tasks", plain, "body")).unwrap();
    let refused = write(
        &space,
        plain,
        RichTextEdit::at(body.version()).replace("Plain.", "<b>Bold.</b>"),
    )
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::EditNotSupported);
    // A node in the middle of a run of text whose sides both reach
    // outside the quote.
    let ask = task(&space, "Ask about it.");
    let body = now(space.read_rich_text("tasks", ask, "body")).unwrap();
    let refused = write(
        &space,
        ask,
        RichTextEdit::at(body.version()).replace("about", format!("{mention} about")),
    )
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::EditNotSupported);
}

#[test]
fn a_version_is_held_for_ten_minutes_from_its_last_use() {
    // NOC-566, A: its read or an edit made with it.
    let (_db, space, clock) = space();
    let task = task(&space, "We ship on Friday.");
    let body = now(space.read_rich_text("tasks", task, "body")).unwrap();
    clock.fetch_add(TEN_MINUTES - 1, Ordering::SeqCst);
    write(
        &space,
        task,
        RichTextEdit::at(body.version()).replace("Friday", "Monday"),
    )
    .unwrap();
    // Ten minutes after the read, but not after the edit.
    clock.fetch_add(TEN_MINUTES - 1, Ordering::SeqCst);
    write(
        &space,
        task,
        RichTextEdit::at(body.version()).replace("Monday", "Tuesday"),
    )
    .unwrap();
    clock.fetch_add(TEN_MINUTES, Ordering::SeqCst);
    let refused = write(
        &space,
        task,
        RichTextEdit::at(body.version()).replace("Tuesday", "Wednesday"),
    )
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::VersionExpired);
    assert_eq!(markdown(&space, task), "We ship on Tuesday.");
}

#[test]
fn a_version_of_another_database_is_version_expired() {
    let (_db, space, _) = space();
    let (_other_db, other, _) = self::space();
    let task = task(&space, "We ship on Friday.");
    let elsewhere = self::task(&other, "We ship on Friday.");
    let body = now(other.read_rich_text("tasks", elsewhere, "body")).unwrap();
    let refused = write(
        &space,
        task,
        RichTextEdit::at(body.version()).replace("Friday", "Monday"),
    )
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::VersionExpired);
}

#[test]
fn a_version_of_another_field_is_invalid_value() {
    let (_db, space, _) = space();
    let task = task(&space, "We ship on Friday.");
    now(space.update(
        "tasks",
        task,
        [("notes", RichText::from_markdown("Friday."))],
    ))
    .unwrap();
    let notes = now(space.read_rich_text("tasks", task, "notes")).unwrap();
    let refused = write(
        &space,
        task,
        RichTextEdit::at(notes.version()).replace("Friday", "Monday"),
    )
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
    assert_eq!(markdown(&space, task), "We ship on Friday.");
}

#[test]
fn a_read_of_a_field_that_is_not_rich_text_or_of_no_object_is_refused() {
    let (_db, space, _) = space();
    let task = task(&space, "Plan.");
    assert_eq!(
        now(space.read_rich_text("tasks", task, "title"))
            .unwrap_err()
            .code(),
        ErrorCode::InvalidValue
    );
    assert_eq!(
        now(space.read_rich_text("tasks", ObjectId(ncdb_core::ids::ObjectId([7; 16])), "body"))
            .unwrap_err()
            .code(),
        ErrorCode::NotFound
    );
}

#[test]
fn a_field_nothing_was_written_to_reads_as_empty_and_takes_an_append() {
    let (_db, space, _) = space();
    let task = now(space.create("tasks", [("title", Value::from("a"))]))
        .unwrap()
        .ids[0];
    let body = now(space.read_rich_text("tasks", task, "body")).unwrap();
    assert_eq!(body.markdown(), "");
    write(
        &space,
        task,
        RichTextEdit::at(body.version()).append("First."),
    )
    .unwrap();
    assert_eq!(markdown(&space, task), "First.");
}
