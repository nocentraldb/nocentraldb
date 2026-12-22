//! A member added to a space while its connection opens (NOC-1022): the
//! relay read the member's spaces for `welcome` before the add, and the
//! connection was not yet listed for `added` when the add's push looked
//! for it. The member still learns of the space on that connection, in
//! `welcome` or through `added`.

use std::time::Duration;

use ncdb_core::cbor::Value;
use ncdb_core::membership::Role;

#[path = "../tests/support/mod.rs"]
mod support;

use super::hold;
use support::space::{self, Space};
use support::*;

/// Whether `message` is `added` for `space`.
fn added(message: &Value, space: &[u8]) -> bool {
    kind(message) == "added" && bytes(field(message, 3)) == space
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_added_while_its_connection_opens_learns_of_the_space() {
    let (addr, _dir) = server().await;
    let (mut creator, _) = Client::member(addr, 0).await;
    let mut space = Space::new(0);
    let genesis = space.genesis.clone();
    creator.push(1, space.space, &[&genesis]).await;

    let mut hold = hold::after_read(space::id(1));
    let joining = tokio::spawn(async move { Client::member(addr, 1).await });
    hold.reached().await;
    let add = space.add(0, 1, Role::Writer, &[&genesis]);
    let results = creator.push(2, space.space, &[&add]).await;
    assert_eq!(results, [accepted(2)]);
    hold.release();

    let (mut member, welcome) = joining.await.expect("the member connects");
    if welcome.spaces.contains(&space.space.0.to_vec()) {
        return;
    }
    let next = tokio::time::timeout(Duration::from_secs(2), member.recv())
        .await
        .expect("the member learns of the space");
    assert!(added(&next, &space.space.0), "{next:?}");
}
