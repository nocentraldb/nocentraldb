//! A database reads its own member id before any space holds it (NOC-665;
//! the owner's NOC-661 C, Carsten, 2026-11-29): `Db::member()` off the open
//! database, and `Invitation::member()` off the invitation an admin is
//! handed. Both are the id an admin's `members().list()` shows once it has
//! added the member.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ed25519_dalek::SigningKey;

use super::tests::{now, of_account, space, writer};
use super::{Invitation, MemberId};
use crate::db::{Db, OpenOptions};

const LOCK: &str = include_str!("../../tests/model/model.lock.json");

fn open(options: OpenOptions) -> Db {
    now(Db::open(options)).expect("the test lock opens")
}

/// The id the admin's list shows for the member that is not the admin.
fn listed_id(project: &crate::space::Space) -> MemberId {
    let members = now(project.members().list()).unwrap();
    members
        .iter()
        .find(|m| !m.is_self)
        .expect("the added member")
        .id
}

#[test]
fn a_fresh_database_reads_its_id_before_any_add_and_the_admin_lists_the_same() {
    let account = SigningKey::from_bytes(&[9; 32]);
    let admin = of_account(1, &account);
    let fresh = of_account(2, &account);
    assert!(now(fresh.spaces().list()).unwrap().is_empty());

    let before = fresh.member();
    let invitation = now(fresh.invitation());
    assert_eq!(invitation.member(), before);

    let project = space(&admin);
    now(project.members().add(&invitation, writer())).unwrap();
    assert_eq!(listed_id(&project), before);
    assert_eq!(fresh.member(), before);
}

#[test]
fn a_sub_agents_database_reads_its_id_before_its_parent_adds_it() {
    let account = SigningKey::from_bytes(&[0x5a; 32]);
    let parent = now(Db::open_as(
        OpenOptions::new(LOCK).in_memory().agent(),
        [7; 32],
        [7 ^ 0x80; 32],
        account,
    ))
    .expect("the test lock opens");
    let child = open(OpenOptions::new(LOCK).in_memory().sub_agent());

    let before = child.member();
    let invitation = now(child.invitation());
    assert_eq!(invitation.member(), before);

    let adhoc = space(&parent);
    now(adhoc.members().add(&invitation, writer())).unwrap();
    assert_eq!(listed_id(&adhoc), before);
}

#[test]
fn a_database_waiting_to_be_paired_reads_its_id_too() {
    let waiting = open(OpenOptions::new(LOCK).in_memory().pairing());
    assert_eq!(now(waiting.invitation()).member(), waiting.member());
}

#[test]
fn an_invitation_read_from_its_text_holds_the_same_id() {
    let db = of_account(3, &SigningKey::from_bytes(&[4; 32]));
    let text = now(db.invitation()).to_string();
    let read: Invitation = text.parse().unwrap();
    assert_eq!(read.member(), db.member());
}

#[test]
fn two_databases_have_two_ids() {
    let account = SigningKey::from_bytes(&[9; 32]);
    assert_ne!(
        of_account(1, &account).member(),
        of_account(2, &account).member()
    );
}
