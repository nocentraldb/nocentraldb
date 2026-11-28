//! A member of another account than the space's creating account (RFC
//! 0013, "A member of another account"): until a dependency update, the
//! fold parks its rich-text updates, so the SDK refuses each of its
//! rich-text writes before it is written, with `RichTextOtherAccount`. Its
//! binding opens read-only, and a move or copy of a written rich-text
//! field into a space of another creating account is refused alike. A
//! member of the creating account writes as before.
//!
//! Built only with the compiler cfg `ncdb_rich_text` (NOC-468).

use ed25519_dalek::SigningKey;

use crate::error::ErrorCode;
use crate::id::ObjectId;
use crate::members::tests::copy;
use crate::members::{AddMember, Role};
use crate::rich_text;
use crate::rich_text_field_tests::{lock, now};
use crate::space::Space;
use crate::value::Value;
use crate::{Db, OpenOptions, RichText};

/// A database in memory of the member `who` of `account`, with the
/// rich-text lock.
fn of_account(who: u8, account: &SigningKey) -> Db {
    let options = OpenOptions::new(&lock()).in_memory();
    now(Db::open_as(
        options,
        [who; 32],
        [who ^ 0x80; 32],
        account.clone(),
    ))
    .unwrap()
}

fn creating() -> SigningKey {
    SigningKey::from_bytes(&[9; 32])
}

fn another() -> SigningKey {
    SigningKey::from_bytes(&[10; 32])
}

/// The space `admin` created, with `member` added as a writer and holding
/// it; the member's handle on it.
fn shared(admin: &Db, member: &Db) -> (Space, Space) {
    let space = now(admin.spaces().create()).unwrap();
    let invitation = now(member.invitation());
    let options = AddMember {
        role: Role::Writer,
        fingerprint: Some(invitation.fingerprint()),
    };
    now(space.members().add(&invitation, options)).unwrap();
    copy(admin, member, &space);
    let on_member = now(member.spaces().get(space.id())).unwrap();
    (space, on_member)
}

/// A task the admin created in `space`, which `member` then holds.
fn task(admin: &Db, member: &Db, space: &Space) -> ObjectId {
    let task = now(space.create("tasks", [("title", Value::from("T"))]))
        .unwrap()
        .ids[0];
    copy(admin, member, space);
    task
}

#[test]
fn a_first_document_by_a_member_of_another_account_is_refused() {
    let admin = of_account(1, &creating());
    let member = of_account(2, &another());
    let (space, on_member) = shared(&admin, &member);
    let task = task(&admin, &member, &space);

    let refused =
        now(on_member.update("tasks", task, [("body", RichText::from_markdown("Hello"))]))
            .unwrap_err();

    assert_eq!(refused.code(), ErrorCode::RichTextOtherAccount);
}

#[test]
fn a_member_of_the_creating_account_writes_a_first_document() {
    let admin = of_account(1, &creating());
    let member = of_account(2, &creating());
    let (space, on_member) = shared(&admin, &member);
    let task = task(&admin, &member, &space);

    now(on_member.update("tasks", task, [("body", RichText::from_markdown("Hello"))])).unwrap();
}

#[test]
fn a_write_that_touches_no_rich_text_field_is_not_refused() {
    let admin = of_account(1, &creating());
    let member = of_account(2, &another());
    let (space, on_member) = shared(&admin, &member);
    let task = task(&admin, &member, &space);

    now(on_member.update("tasks", task, [("title", Value::from("U"))])).unwrap();
}

#[test]
fn the_binding_of_a_member_of_another_account_opens_read_only_with_its_reason() {
    let admin = of_account(1, &creating());
    let member = of_account(2, &another());
    let (space, _) = shared(&admin, &member);
    let task = task(&admin, &member, &space);

    let opened = rich_text::open(&mut member.lock(), space.id(), "tasks", task, "body").unwrap();

    assert!(!opened.writable);
    assert!(opened.other_account);
    rich_text::release(&mut member.lock(), &opened.binding).unwrap();
}

#[test]
fn a_move_of_a_written_rich_text_field_into_a_space_of_another_creating_account_is_refused() {
    // The admin, of the creating account, moves a task with a body into a
    // space the member's account created, where the admin writes.
    let admin = of_account(1, &creating());
    let member = of_account(2, &another());
    let from = now(admin.spaces().create()).unwrap();
    let task = now(from.create(
        "tasks",
        [
            ("title", Value::from("T")),
            ("body", RichText::from_markdown("Hi")),
        ],
    ))
    .unwrap()
    .ids[0];
    let (_, theirs) = shared(&member, &admin);
    let object = now(from.get("tasks", task)).unwrap().unwrap();

    let refused = now(from.move_objects(&[object], &theirs)).unwrap_err();

    assert_eq!(refused.code(), ErrorCode::RichTextOtherAccount);
    let still = now(from.get("tasks", task)).unwrap();
    assert!(still.is_some(), "nothing moved");
}
