//! Control changes that are not stored (NOC-813): when SQLite fails while
//! `apply::controls` stores what `keys` or a relay error carried, nothing
//! of them is kept, and the space's state in memory is read again from the
//! log, so it holds the membership the log holds.

use ncdb_core::change::Change;
use ncdb_core::field_op;
use ncdb_core::ids::{ObjectId as CoreObjectId, SpaceId};
use ncdb_core::membership::Role;

use super::super::wire::Entry;
use super::{controls, removal};
use crate::db::{Inner, OpenOptions, SpaceState, lock};
use crate::keys::{Keys, Secrets};
use crate::sync::tests::support::*;

/// The simulated admin who creates the space.
const ADMIN: Who = 0;
/// The member whose database syncs.
const ME: Who = 1;
/// A member the admin adds in a change that is not stored.
const OTHER: Who = 2;

/// The database of `ME` in `dir`, syncing with the relay at `url`.
async fn open_at(dir: &TempDir, url: &str) -> crate::Db {
    let key_file = dir.0.join("member.key");
    let keys = Keys::of_account(Secrets::new([ME; 32], [ME ^ 0x80; 32]), account());
    std::fs::write(&key_file, keys.encode()).unwrap();
    let options = OpenOptions::new(LOCK)
        .path(dir.0.join("data"))
        .key_file(key_file)
        .relay(url);
    crate::Db::open(options).await.expect("the test lock opens")
}

/// Makes every store into the log of the database in `dir` fail in SQLite
/// from now on, through a connection of its own.
pub(crate) fn fail_stores(dir: &TempDir) {
    let file = dir.0.join("data").join(crate::db::DATABASE_FILE);
    let conn = rusqlite::Connection::open(file).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_store BEFORE INSERT ON log
         BEGIN SELECT RAISE(ABORT, 'a store that fails'); END;",
    )
    .unwrap();
}

/// Whether the checks of `space` in memory resolve as its log does.
pub(crate) fn as_the_log_holds(inner: &Inner, space: SpaceId) -> bool {
    let read_again = SpaceState::from_log(&inner.view, space, inner.member.key());
    inner.spaces[&space].checks.resolved() == read_again.checks.resolved()
}

/// A space of `ADMIN`'s with `ME` as a writer, which `ME`'s database in
/// `dir` pulled, with its sync paused; and the space's last control change.
async fn joined(dir: &TempDir, relay: &LocalRelay) -> (crate::Db, space::Space, Change) {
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
    let db = open_at(dir, &relay.url()).await;
    eventually("the task", || {
        lock(&db.inner).view.state(space.space, task.id()).is_some()
    })
    .await;
    db.sync().pause().await;
    (db, space, envelope)
}

fn role(inner: &Inner, space: SpaceId, who: Who) -> Option<Role> {
    inner.spaces[&space].checks.resolved().role(space::id(who))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_control_change_keys_carried_that_is_not_stored_leaves_the_state_as_the_log_holds_it() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let (db, mut space, last) = joined(&dir, &relay).await;
    let other = space.add(ADMIN, OTHER, Role::Writer, &[&last]);
    fail_stores(&dir);

    let mut inner = lock(&db.inner);
    let entry = Entry {
        position: 6,
        frame: other.bytes().to_vec(),
    };
    assert!(controls(&mut inner, space.space, vec![entry]).is_err());

    assert_eq!(inner.view.state(space.space, other.id()), None);
    assert_eq!(role(&inner, space.space, OTHER), None);
    assert!(as_the_log_holds(&inner, space.space));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_an_error_carried_that_is_not_stored_leaves_the_state_as_the_log_holds_it() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let (db, mut space, last) = joined(&dir, &relay).await;
    let removed = space.remove(ADMIN, ME, 0, &[&last]);
    fail_stores(&dir);

    let mut inner = lock(&db.inner);
    let entry = Entry {
        position: 6,
        frame: removed.bytes().to_vec(),
    };
    assert!(removal(&mut inner, space.space, entry).is_err());

    assert_eq!(inner.view.state(space.space, removed.id()), None);
    assert_eq!(role(&inner, space.space, ME), Some(Role::Writer));
    assert!(as_the_log_holds(&inner, space.space));
}
