//! The refusals a member pushes again once the relay holds the space
//! with the member in it again, or its epoch changed (NOC-818): those by
//! which the relay said that the space or the member's membership was
//! missing. A refusal of the change itself stays.

use ncdb_core::ids::{ChangeId as CoreChangeId, SpaceId as CoreSpaceId};

use super::{added, pushed, welcome};
use crate::Db;
use crate::db::{Inner, lock};
use crate::sync::tests::support::*;
use crate::sync::wire::Pushed;
use crate::value::Value;

const ME: Who = 1;

/// The codes [`refused`] gives its changes, one each.
const CODES: [&str; 3] = ["unknown_space", "not_member", "author_not_member"];

/// A database whose relay is cut off, with a space and three changes of
/// this member's in it, which the relay refused with `unknown_space`,
/// `not_member` and `author_not_member`, in the relay epoch `epoch`.
async fn refused(epoch: [u8; 16]) -> (LocalRelay, Db, CoreSpaceId, Vec<CoreChangeId>) {
    refused_with(epoch, CODES).await
}

/// A database whose relay is cut off, with a space and one change of this
/// member's in it for each of `codes`, which the relay refused with that
/// code, in the relay epoch `epoch`.
async fn refused_with<const N: usize>(
    epoch: [u8; 16],
    codes: [&str; N],
) -> (LocalRelay, Db, CoreSpaceId, Vec<CoreChangeId>) {
    let relay = LocalRelay::start().await;
    relay.proxy.cut();
    let db = open(ME, &relay.url()).await;
    let space = db.spaces().create().await.unwrap();
    let mut ids = Vec::new();
    for _ in 0..N {
        let written = space
            .write(|tx| {
                tx.create("tasks", [("title", Value::from("refused"))])?;
                Ok(())
            })
            .await
            .unwrap();
        ids.push(written.change.0);
    }
    let space = space.id().0;
    {
        let mut inner = lock(&db.inner);
        welcome(&mut inner, epoch, &[]).unwrap();
        let results = codes
            .into_iter()
            .map(|code| Pushed::Rejected(code.to_owned()))
            .collect();
        pushed(&mut inner, space, &ids, results).unwrap();
    }
    (relay, db, space, ids)
}

/// Whether the change `id` of `space` is still refused, in the log and in
/// what sync keeps of the refused changes.
fn still_refused(inner: &Inner, space: CoreSpaceId, id: CoreChangeId) -> bool {
    let kept = inner
        .sync
        .as_ref()
        .and_then(|sync| sync.refused.get(&space))
        .is_some_and(|kept| kept.contains_key(&id));
    let logged = inner.view.relay_refusal(space, id).is_some();
    assert_eq!(kept, logged, "sync and the log agree");
    logged
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_epoch_pushes_again_only_what_the_space_missing_at_the_relay_refused() {
    let (_relay, db, space, ids) = refused([1; 16]).await;
    let mut inner = lock(&db.inner);
    welcome(&mut inner, [2; 16], &[]).unwrap();
    assert!(!still_refused(&inner, space, ids[0]), "unknown_space");
    assert!(!still_refused(&inner, space, ids[1]), "not_member");
    assert!(still_refused(&inner, space, ids[2]), "author_not_member");
    let unconfirmed: Vec<CoreChangeId> = inner
        .view
        .unconfirmed(space)
        .unwrap()
        .iter()
        .map(|change| change.id())
        .filter(|id| ids.contains(id))
        .collect();
    assert_eq!(unconfirmed, ids[..2]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_epoch_keeps_the_refusals_until_the_relay_names_the_space() {
    let (_relay, db, space, ids) = refused([1; 16]).await;
    let mut inner = lock(&db.inner);
    welcome(&mut inner, [1; 16], &[]).unwrap();
    assert!(still_refused(&inner, space, ids[0]));
    assert!(still_refused(&inner, space, ids[1]));

    assert!(added(&mut inner, space).unwrap(), "pushed again");
    assert!(!still_refused(&inner, space, ids[0]));
    assert!(!still_refused(&inner, space, ids[1]));
    assert!(still_refused(&inner, space, ids[2]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_welcome_that_names_the_space_pushes_again_what_its_absence_refused() {
    let (_relay, db, space, ids) = refused([1; 16]).await;
    let mut inner = lock(&db.inner);
    welcome(&mut inner, [1; 16], &[space]).unwrap();
    assert!(!still_refused(&inner, space, ids[0]));
    assert!(!still_refused(&inner, space, ids[1]));
    assert!(still_refused(&inner, space, ids[2]));
}

#[tokio::test(flavor = "multi_thread")]
async fn each_welcome_pushes_again_what_an_unsupported_suite_refused() {
    let codes = ["unsupported_suite", "author_not_member"];
    let (_relay, db, space, ids) = refused_with([1; 16], codes).await;
    let mut inner = lock(&db.inner);
    assert!(
        !added(&mut inner, space).unwrap(),
        "added pushes nothing again"
    );
    assert!(still_refused(&inner, space, ids[0]));

    // A new connection, to the same epoch, that names no space.
    welcome(&mut inner, [1; 16], &[]).unwrap();
    assert!(!still_refused(&inner, space, ids[0]), "unsupported_suite");
    assert!(still_refused(&inner, space, ids[1]), "author_not_member");
}
