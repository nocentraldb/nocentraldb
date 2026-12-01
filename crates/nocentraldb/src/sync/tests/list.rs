//! `spaces().list()` on spaces a simulated admin shares with the member
//! (RFC 0009, "Spaces" and "Spaces of another model"): the admin's
//! control changes are folded into the member's copy as a pull folds
//! them, without a relay, since the relay serves no change to a member it
//! removed (RFC 0007, "The protocol").

use ncdb_core::change::Change;
use ncdb_core::membership::Role as CoreRole;
use ncdb_core::model_lock::ModelLock;

use super::support::{LOCK, Who, now, space};
use crate::db::{Db, OpenOptions, SpaceState};
use crate::id::SpaceId;
use crate::list::{SpaceInfo, SpaceModel};
use crate::members::Role;

/// The simulated admin who creates the space.
const ADMIN: Who = 0;
/// The member whose database lists its spaces.
const ME: Who = 1;

/// The `model.id` of the test lock.
fn model_id() -> [u8; 16] {
    ModelLock::from_json(LOCK)
        .expect("the test lock")
        .model
        .id
        .0
}

/// The database of `ME`, of the simulated account, without a relay.
fn database() -> Db {
    let options = OpenOptions::new(LOCK).in_memory();
    now(Db::open_as(
        options,
        [ME; 32],
        [ME ^ 0x80; 32],
        space::account(),
    ))
    .expect("the test lock opens")
}

/// Folds `changes` into the database's copy, as a pull folds them.
fn receive(db: &Db, changes: &[&Change]) {
    let mut inner = db.lock();
    let inner = &mut *inner;
    for change in changes {
        let space = change.header().space;
        let state = inner
            .spaces
            .entry(space)
            .or_insert_with(|| SpaceState::new(space, inner.member.key()));
        inner
            .view
            .receive(change.bytes(), &mut state.checks)
            .expect("the change folds");
    }
}

/// A space of `ADMIN`'s whose genesis names `model_id`, with `ME` added as
/// `role`, and `ME`'s key envelope when `key` holds. Returns the space and
/// its changes, in order.
fn shared(model_id: [u8; 16], role: CoreRole, key: bool) -> (space::Space, Vec<Change>) {
    let mut space = space::Space::with_model(ADMIN, [7; 16], model_id);
    let genesis = space.genesis.clone();
    let add = space.add(ADMIN, ME, role, &[&genesis]);
    let own = space.envelope(ADMIN, ADMIN, &[&add]);
    let mut changes = vec![genesis, add, own];
    if key {
        let last = changes.last().expect("the admin's envelope").clone();
        changes.push(space.envelope(ADMIN, ME, &[&last]));
    }
    (space, changes)
}

/// The changes, as references.
fn all(changes: &[Change]) -> Vec<&Change> {
    changes.iter().collect()
}

#[test]
fn a_space_the_member_was_added_to_is_listed_with_its_role() {
    let db = database();
    let (space, changes) = shared(model_id(), CoreRole::Writer, true);
    receive(&db, &all(&changes));

    let listed = now(db.spaces().list()).unwrap();

    assert_eq!(
        listed,
        vec![SpaceInfo {
            id: SpaceId(space.space),
            role: Some(Role::Writer),
            joining: false,
            model: Some(SpaceModel::Ours),
        }]
    );
}

#[test]
fn a_space_the_member_was_removed_from_is_listed_without_a_role() {
    let db = database();
    let (mut space, changes) = shared(model_id(), CoreRole::Reader, true);
    let last = changes.last().expect("the member's envelope");
    let removed = space.remove(ADMIN, ME, 0, &[last]);
    receive(&db, &all(&changes));
    receive(&db, &[&removed]);

    let listed = now(db.spaces().list()).unwrap();

    assert_eq!(
        listed,
        vec![SpaceInfo {
            id: SpaceId(space.space),
            role: None,
            joining: false,
            model: Some(SpaceModel::Ours),
        }]
    );
}

#[test]
fn a_space_of_another_model_is_listed_as_another() {
    let db = database();
    let (space, changes) = shared([1; 16], CoreRole::Writer, true);
    receive(&db, &all(&changes));

    let listed = now(db.spaces().list()).unwrap();

    assert_eq!(
        listed,
        vec![SpaceInfo {
            id: SpaceId(space.space),
            role: Some(Role::Writer),
            joining: false,
            model: Some(SpaceModel::Another),
        }]
    );
}

#[test]
fn a_space_whose_key_has_not_arrived_is_listed_as_joining_with_its_role_and_no_model() {
    let db = database();
    let (space, changes) = shared(model_id(), CoreRole::Writer, false);
    receive(&db, &all(&changes));

    let listed = now(db.spaces().list()).unwrap();

    assert_eq!(
        listed,
        vec![SpaceInfo {
            id: SpaceId(space.space),
            role: Some(Role::Writer),
            joining: true,
            model: None,
        }]
    );
}

#[test]
fn a_space_the_relay_named_before_any_change_of_it_is_joining_without_a_role() {
    let db = database();
    let space = ncdb_core::ids::SpaceId([9; 16]);
    {
        let mut inner = db.lock();
        let state = SpaceState::new(space, inner.member.key());
        inner.spaces.insert(space, state);
    }

    let listed = now(db.spaces().list()).unwrap();

    assert_eq!(
        listed,
        vec![SpaceInfo {
            id: SpaceId(space),
            role: None,
            joining: true,
            model: None,
        }]
    );
}

#[test]
fn a_joining_space_whose_member_was_removed_before_it_opened_leaves_the_list() {
    let db = database();
    let (mut space, changes) = shared(model_id(), CoreRole::Writer, false);
    let last = changes.last().expect("the admin's envelope");
    let removed = space.remove(ADMIN, ME, 0, &[last]);
    receive(&db, &all(&changes));
    assert!(now(db.spaces().list()).unwrap()[0].joining);

    receive(&db, &[&removed]);

    assert_eq!(now(db.spaces().list()).unwrap(), vec![]);
}

#[tokio::test]
async fn subscribe_yields_a_list_without_a_joining_space_once_its_member_is_removed() {
    let db = database();
    let (mut space, changes) = shared(model_id(), CoreRole::Writer, false);
    let last = changes.last().expect("the admin's envelope");
    let removed = space.remove(ADMIN, ME, 0, &[last]);
    receive(&db, &all(&changes));
    let mut lists = db.spaces().subscribe();
    assert!(next(&mut lists).await[0].joining);

    receive(&db, &[&removed]);
    db.lock().status.notify();

    assert!(next(&mut lists).await.is_empty());
}

#[test]
fn get_on_a_joining_space_is_not_found() {
    let db = database();
    let (space, changes) = shared(model_id(), CoreRole::Writer, false);
    receive(&db, &all(&changes));

    let error = now(db.spaces().get(SpaceId(space.space))).expect_err("no handle while joining");

    assert_eq!(error.code(), crate::ErrorCode::NotFound);
}

#[test]
fn a_joining_space_is_listed_as_open_once_its_key_envelope_folds() {
    let db = database();
    let (space, changes) = shared(model_id(), CoreRole::Writer, true);
    let (envelope, controls) = changes.split_last().expect("the member's envelope");
    receive(&db, &all(controls));
    assert!(now(db.spaces().list()).unwrap()[0].joining);

    receive(&db, &[envelope]);

    assert_eq!(
        now(db.spaces().list()).unwrap(),
        vec![SpaceInfo {
            id: SpaceId(space.space),
            role: Some(Role::Writer),
            joining: false,
            model: Some(SpaceModel::Ours),
        }]
    );
    assert!(now(db.spaces().get(SpaceId(space.space))).is_ok());
}

#[tokio::test]
async fn subscribe_yields_the_joining_entry_and_then_the_opened_one() {
    let db = database();
    let (space, changes) = shared(model_id(), CoreRole::Writer, true);
    let (envelope, controls) = changes.split_last().expect("the member's envelope");
    let mut lists = db.spaces().subscribe();
    assert!(next(&mut lists).await.is_empty());

    receive(&db, &all(controls));
    db.lock().status.notify();
    let joining = next(&mut lists).await;
    receive(&db, &[envelope]);
    db.lock().status.notify();
    let opened = next(&mut lists).await;

    let id = SpaceId(space.space);
    assert_eq!(
        (joining[0].id, joining[0].joining, joining[0].model),
        (id, true, None)
    );
    assert_eq!(
        (opened[0].id, opened[0].joining, opened[0].model),
        (id, false, Some(SpaceModel::Ours))
    );
}

/// The next list `stream` yields, within a few seconds.
async fn next(
    stream: &mut (impl futures_core::Stream<Item = Vec<SpaceInfo>> + Unpin),
) -> Vec<SpaceInfo> {
    let item = std::future::poll_fn(|cx| std::pin::Pin::new(&mut *stream).poll_next(cx));
    tokio::time::timeout(std::time::Duration::from_secs(20), item)
        .await
        .expect("a list in time")
        .expect("the stream does not end")
}
