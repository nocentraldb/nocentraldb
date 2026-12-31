//! A member that joins a space reads the space's control changes through
//! `keys` before its first pull, so it opens each sealed change as its page
//! arrives, instead of rejecting the whole history with "no key" until the
//! pull reaches its envelope at the head of the log (RFC 0006, "A space
//! being joined"; RFC 0007, "Keys and the person-key store"; NOC-658).
//! Against a relay whose `keys` refuses the widened request or answers
//! without the membership entries, it pulls as before and still joins.

use std::time::{Duration, Instant};

use super::keys_relay::{Keys, KeysRelay};
use super::support::*;
use crate::db::Db;
use crate::id::ObjectId;
use crate::members::{AddMember, Role};
use crate::space::Space;
use crate::value::Value;

const ADMIN: Who = 1;
const JOINER: Who = 2;

/// More changes than three pages of a pull.
const LONG: usize = 600;

/// The admin's space with `changes` tasks, one write each, synced.
async fn long_space(admin: &Db, changes: usize) -> (Space, Vec<ObjectId>) {
    let project = now(admin.spaces().create()).unwrap();
    let mut tasks = Vec::with_capacity(changes);
    for n in 0..changes {
        let written = now(project.write(|tx| {
            tx.create("tasks", [("title", Value::from(format!("task {n}")))])?;
            Ok(())
        }))
        .unwrap();
        tasks.push(written.ids[0]);
    }
    synced(admin).await;
    (project, tasks)
}

/// The admin adds `joiner` to `project` as a reader.
async fn add(admin: &Db, project: &Space, joiner: &Db) {
    let invitation = now(joiner.invitation());
    let reader = AddMember {
        role: Role::Reader,
        fingerprint: None,
    };
    now(project.members().add(&invitation, reader)).unwrap();
    synced(admin).await;
}

/// What a joining copy went through until it caught up.
struct Joined {
    /// The most changes of the space it held as rejected at once.
    most_rejected: u64,
    /// Whether the space opened while its initial sync was not complete.
    opened_early: bool,
    /// Whether the space was open while the copy gave its own member no
    /// role in it.
    open_without_role: bool,
}

/// Watches `db`'s copy of `project` until it opened and caught up.
async fn follow(db: &Db, project: &Space) -> Joined {
    let copy = handle(db, project.id().0);
    let started = Instant::now();
    let mut joined = Joined {
        most_rejected: 0,
        opened_early: false,
        open_without_role: false,
    };
    loop {
        let status = copy.status().current();
        let rejected: u64 = status.rejected.values().sum();
        joined.most_rejected = joined.most_rejected.max(rejected);
        let opened = now(db.spaces().get(project.id())).is_ok();
        let caught_up = status.initial_sync_complete && status.behind == 0;
        joined.opened_early |= opened && !caught_up;
        joined.open_without_role |= opened && {
            let inner = crate::db::lock(&db.inner);
            let me = inner.member.key().id();
            inner.spaces[&project.id().0]
                .checks
                .resolved()
                .role(me)
                .is_none()
        };
        if opened && caught_up {
            return joined;
        }
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "the copy caught up in time"
        );
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

/// Every task of `tasks` reads on `db`'s copy of `project`.
async fn reads_every_task(db: &Db, project: &Space, tasks: &[ObjectId]) {
    eventually("the joiner reads every task", || {
        now(db.spaces().get(project.id())).is_ok_and(|copy| {
            tasks
                .iter()
                .all(|task| now(copy.get("tasks", *task)).unwrap().is_some())
        })
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_joining_member_opens_each_sealed_change_as_its_page_arrives() {
    let relay = LocalRelay::start().await;
    let admin = open(ADMIN, &relay.url()).await;
    let (project, tasks) = long_space(&admin, LONG).await;
    let joiner = open(JOINER, &relay.url()).await;
    synced(&joiner).await;
    // Each page of the pull takes a round trip of 100 ms or more.
    relay.proxy.slow(Duration::from_millis(50));
    add(&admin, &project, &joiner).await;

    let joined = follow(&joiner, &project).await;
    assert_eq!(joined.most_rejected, 0, "no change waited for its key");
    assert!(
        joined.opened_early,
        "the space opened before the pull ended"
    );
    reads_every_task(&joiner, &project, &tasks).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_keys_answer_in_many_pages_is_read_to_its_last() {
    let relay = LocalRelay::start().await;
    let admin = open(ADMIN, &relay.url()).await;
    let (project, tasks) = long_space(&admin, LONG).await;
    let paged = KeysRelay::start(relay.url(), Keys::OneEntryEach).await;
    let joiner = open(JOINER, &paged.url()).await;
    synced(&joiner).await;
    add(&admin, &project, &joiner).await;

    let joined = follow(&joiner, &project).await;
    // The genesis, the admin's own envelope, the joiner's add and its
    // envelope, one answer each: the last holds no `next`.
    assert_eq!(paged.asked(), 4, "keys requests");
    assert_eq!(joined.most_rejected, 0, "no change waited for its key");
    reads_every_task(&joiner, &project, &tasks).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn against_a_relay_that_refuses_the_widened_keys_a_member_still_joins() {
    let relay = LocalRelay::start().await;
    let admin = open(ADMIN, &relay.url()).await;
    let (project, tasks) = long_space(&admin, 40).await;
    let older = KeysRelay::start(relay.url(), Keys::Malformed).await;
    let joiner = open(JOINER, &older.url()).await;
    synced(&joiner).await;
    add(&admin, &project, &joiner).await;

    follow(&joiner, &project).await;
    assert!(older.asked() >= 1, "the joiner asked for keys");
    reads_every_task(&joiner, &project, &tasks).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn against_an_older_relay_whose_keys_holds_no_members_a_member_still_joins() {
    let relay = LocalRelay::start().await;
    let admin = open(ADMIN, &relay.url()).await;
    let (project, tasks) = long_space(&admin, 40).await;
    let older = KeysRelay::start(relay.url(), Keys::WithoutMembers).await;
    let joiner = open(JOINER, &older.url()).await;
    synced(&joiner).await;
    add(&admin, &project, &joiner).await;

    follow(&joiner, &project).await;
    assert_eq!(older.asked(), 1, "one answer without next ends keys");
    reads_every_task(&joiner, &project, &tasks).await;
}

/// The joiner's add depends on control changes `keys` must bring too: the
/// admin's own envelope at the head of the log, and the envelope to a
/// second writer in the middle of it. The joiner holds its role as soon as
/// the space opens, and no change of either writer waits.
#[tokio::test(flavor = "multi_thread")]
async fn a_joining_member_holds_its_role_as_soon_as_the_space_opens() {
    let relay = LocalRelay::start().await;
    let admin = open(ADMIN, &relay.url()).await;
    let (project, mut tasks) = long_space(&admin, LONG / 2).await;
    let second = open(3, &relay.url()).await;
    synced(&second).await;
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    now(project.members().add(&now(second.invitation()), writer)).unwrap();
    synced(&admin).await;
    let mut on_second = Err(());
    eventually("the second writer joined", || {
        on_second = now(second.spaces().get(project.id())).map_err(|_| ());
        on_second.is_ok()
    })
    .await;
    let on_second = on_second.unwrap();
    for n in 0..LONG / 2 {
        let written = now(on_second.write(|tx| {
            tx.create("tasks", [("title", Value::from(format!("second {n}")))])?;
            Ok(())
        }))
        .unwrap();
        tasks.push(written.ids[0]);
    }
    synced(&second).await;
    let joiner = open(JOINER, &relay.url()).await;
    synced(&joiner).await;
    relay.proxy.slow(Duration::from_millis(50));
    add(&admin, &project, &joiner).await;

    let joined = follow(&joiner, &project).await;
    assert!(
        !joined.open_without_role,
        "the joiner held its role once open"
    );
    assert_eq!(joined.most_rejected, 0, "no change waited");
    reads_every_task(&joiner, &project, &tasks).await;
}
