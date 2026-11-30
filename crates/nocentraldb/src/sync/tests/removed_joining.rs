//! A member removed from a space before its device ever opened it
//! (NOC-706): the device learned of the space, so it lists it as joining,
//! but the relay answers `not_member` or `removed_member` before the key
//! envelope arrives. The joining entry then leaves the list, since the
//! space can never open (RFC 0009, "Spaces").

use std::time::Duration;

use super::support::*;
use crate::db::{Db, OpenOptions, SpaceState};
use crate::members::tests::remove;
use crate::members::{AddMember, Invitation, Role};

/// The admin, who creates the space.
const ADMIN: Who = 1;
/// The member the admin adds and removes before its first sync.
const MEMBER: Who = 2;

/// The member's invitation, from a database of its keys without a relay,
/// so that the member's own device does not connect yet.
fn invitation() -> Invitation {
    let options = OpenOptions::new(LOCK).in_memory();
    let offline = now(Db::open_as(
        options,
        [MEMBER; 32],
        [MEMBER ^ 0x80; 32],
        account(),
    ))
    .expect("the test lock opens");
    now(offline.invitation())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_removed_before_its_first_sync_no_longer_lists_the_space() {
    let relay = LocalRelay::start().await;
    let admin = open(ADMIN, &relay.url()).await;
    crate::sync::set_merge_delay(&admin, Duration::from_secs(3600));
    let on_admin = now(admin.spaces().create()).unwrap();

    // The admin adds the member and removes it; both reach the relay
    // before the member's device first syncs the space, so it never gets
    // the space key.
    let invitation = invitation();
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    now(on_admin.members().add(&invitation, writer)).unwrap();
    remove(&admin, &on_admin, &invitation);
    synced(&admin).await;

    // The member's device learned of the space while it was still a
    // member, as from the relay's `added`, and lists it as joining.
    relay.proxy.cut();
    let member = open(MEMBER, &relay.url()).await;
    let space = on_admin.id().0;
    {
        let mut inner = member.lock();
        let state = SpaceState::new(space, inner.member.key());
        inner.spaces.insert(space, state);
    }
    let listed = now(member.spaces().list()).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].joining);
    relay.proxy.restore();

    eventually("the member no longer lists the space", || {
        now(member.spaces().list()).unwrap().is_empty()
    })
    .await;
    let status = synced(&member).await;
    assert!(
        matches!(
            status.error.as_deref(),
            Some("not_member" | "removed_member")
        ),
        "{:?}",
        status.error
    );
    assert!(now(member.spaces().list()).unwrap().is_empty());
}
