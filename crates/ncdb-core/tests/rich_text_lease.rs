//! The device-local table of rich-text client ids (RFC 0013, "Reusing a
//! client id"): per field, the client ids this member used, the nonce of
//! each and the clock it reached. A binding, or an agent's write, leases
//! one for as long as it writes; two at once lease two different ids, and
//! a released id is leased again with the clock it reached. The table is
//! no part of the view: the file keeps it, and no fold touches it.
#![cfg(ncdb_rich_text)]

mod support;

#[path = "support/space.rs"]
mod space;
#[path = "support/view.rs"]
mod view_support;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::ids::{MemberId, ObjectId, SpaceId};
use ncdb_core::rich_text::client_id;
use ncdb_core::view::View;

use view_support::*;

const SPACE: SpaceId = SpaceId([5; 16]);
const T: ObjectId = ObjectId([0x11; 16]);
const ME: MemberId = MemberId([9; 32]);

fn view() -> View {
    View::open_in_memory(&lock()).unwrap()
}

#[test]
fn a_lease_gives_a_client_id_derived_from_the_member_and_its_nonce() {
    let mut view = view();
    let lease = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
    assert_eq!(lease.client, client_id(&ME, &lease.nonce));
    assert_eq!(lease.clock, 0);
}

#[test]
fn two_leases_at_once_get_two_client_ids() {
    let mut view = view();
    let one = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
    let two = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
    assert_ne!(one.client, two.client);
    assert_ne!(one.nonce, two.nonce);
}

#[test]
fn a_released_client_id_is_leased_again_with_the_clock_it_reached() {
    let mut view = view();
    let one = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
    view.release_rich_text(&one, 12).unwrap();
    let again = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
    assert_eq!(
        (again.client, again.nonce, again.clock),
        (one.client, one.nonce, 12)
    );
    // A clock below the one reached never moves it back.
    view.release_rich_text(&again, 3).unwrap();
    let third = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
    assert_eq!(third.clock, 12);
}

#[test]
fn each_field_has_its_own_client_ids() {
    let mut view = view();
    let body = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
    view.release_rich_text(&body, 4).unwrap();
    let notes = view.lease_rich_text(ME, SPACE, TASK, T, "notes").unwrap();
    assert_ne!(body.client, notes.client);
    let other = view
        .lease_rich_text(ME, SPACE, TASK, ObjectId([0x22; 16]), "body")
        .unwrap();
    assert_ne!(body.client, other.client);
}

#[test]
fn leases_are_kept_in_the_file_and_are_no_part_of_the_view() {
    let db = TempDb::new("rich-text-lease");
    let one = {
        let mut view = View::open(&db.0, &lock()).unwrap();
        let one = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
        view.release_rich_text(&one, 7).unwrap();
        one
    };
    let mut view = View::open(&db.0, &lock()).unwrap();
    let again = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
    assert_eq!((again.client, again.clock), (one.client, 7));
}

/// A writer that held a client id and asks for it again gets it back while
/// no other writer holds it (NOC-647): the tab that owns the database runs
/// a new worker once its page is shown again (NOC-332), the old worker
/// gave every lease back, and an open binding takes its own client id
/// again, not the lowest one free. One another writer holds is not given.
#[test]
fn a_client_id_asked_for_again_is_leased_while_free_and_another_when_held() {
    let mut view = view();
    let one = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
    let two = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
    view.release_rich_text(&one, 3).unwrap();
    view.release_rich_text(&two, 9).unwrap();
    let again = view
        .lease_rich_text_preferring(ME, SPACE, TASK, T, "body", Some(two.client))
        .unwrap();
    assert_eq!(
        (again.client, again.nonce, again.clock),
        (two.client, two.nonce, 9)
    );
    let held = view
        .lease_rich_text_preferring(ME, SPACE, TASK, T, "body", Some(two.client))
        .unwrap();
    assert_eq!(held.client, one.client, "the held one is not given twice");
    let unknown = view
        .lease_rich_text_preferring(ME, SPACE, TASK, T, "body", Some(12345))
        .unwrap();
    assert!(![one.client, two.client, 12345].contains(&unknown.client));
}

#[test]
fn a_free_client_id_to_avoid_is_not_leased() {
    // An entry of the outbox in a page waits under that id (RFC 0013,
    // "When the page goes away: the outbox"; NOC-655).
    let mut view = view();
    let one = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
    let two = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
    view.release_rich_text(&one, 3).unwrap();
    view.release_rich_text(&two, 4).unwrap();
    let next = view
        .lease_rich_text_avoiding(ME, SPACE, TASK, T, "body", Some(one.client), &[one.client])
        .unwrap();
    assert_eq!(next.client, two.client);
    let fresh = view
        .lease_rich_text_avoiding(ME, SPACE, TASK, T, "body", None, &[one.client])
        .unwrap();
    assert!(fresh.client != one.client && fresh.client != two.client);
}

#[test]
fn a_client_id_of_the_table_is_found_with_its_nonce_and_clock() {
    let mut view = view();
    let one = view.lease_rich_text(ME, SPACE, TASK, T, "body").unwrap();
    view.release_rich_text(&one, 7).unwrap();
    let found = view
        .rich_text_client(SPACE, TASK, T, "body", one.client)
        .unwrap()
        .unwrap();
    assert_eq!(
        (found.client, found.nonce, found.clock),
        (one.client, one.nonce, 7)
    );
    assert!(
        view.rich_text_client(SPACE, TASK, T, "body", 12345)
            .unwrap()
            .is_none()
    );
    assert!(
        view.rich_text_client(SPACE, TASK, T, "title", one.client)
            .unwrap()
            .is_none()
    );
}
