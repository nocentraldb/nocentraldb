//! A pull page that is not stored (NOC-755): its batch rolls back, and what
//! the page's folds taught the space's state in memory is read again from
//! the log, so the checks never hold membership the log does not.

use ncdb_core::field_op;
use ncdb_core::ids::ObjectId as CoreObjectId;
use ncdb_core::membership::Role;

use super::{failed_page, fold};
use crate::db::lock;
use crate::sync::tests::support::*;

/// The simulated admin who creates the space.
const ADMIN: Who = 0;
/// The member whose database syncs.
const ME: Who = 1;
/// A member the admin adds in the page that is not stored.
const OTHER: Who = 2;

#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_is_not_stored_leaves_the_checks_as_the_log_holds_them() {
    let relay = LocalRelay::start().await;
    let mut space = space::Space::new(ADMIN);
    let genesis = space.genesis.clone();
    let add = space.add(ADMIN, ME, Role::Writer, &[&genesis]);
    let own = space.envelope(ADMIN, ADMIN, &[&add]);
    let envelope = space.envelope(ADMIN, ME, &[&own]);
    let task = space.sealed(
        ADMIN,
        vec![field_op::create(CoreObjectId([1; 16]), "tasks")],
    );
    let mut client = relay.client(ADMIN).await;
    push(&mut client, &[&genesis, &add, &own, &envelope, &task]).await;
    let db = open(ME, &relay.url()).await;
    eventually("the task", || {
        lock(&db.inner).view.state(space.space, task.id()).is_some()
    })
    .await;
    db.sync().pause().await;

    let other = space.add(ADMIN, OTHER, Role::Writer, &[&envelope]);
    let mut inner = lock(&db.inner);
    let role = |inner: &crate::db::Inner, who: Who| {
        inner.spaces[&space.space]
            .checks
            .resolved()
            .role(space::id(who))
    };
    assert!(inner.view.begin_batch().unwrap());
    assert!(fold(&mut inner, space.space, other.bytes()).unwrap());
    // A refusal the page cleared in memory, as `again::check` does.
    let sync = inner.sync.as_mut().unwrap();
    sync.refused
        .entry(space.space)
        .or_default()
        .insert(other.id(), false);
    assert_eq!(role(&inner, OTHER), Some(Role::Writer));

    failed_page(&mut inner, space.space);

    assert_eq!(inner.view.state(space.space, other.id()), None);
    assert_eq!(role(&inner, OTHER), None);
    assert_eq!(role(&inner, ME), Some(Role::Writer));
    let refused = &inner.sync.as_ref().unwrap().refused;
    assert!(refused.get(&space.space).is_none_or(|r| r.is_empty()));
}
