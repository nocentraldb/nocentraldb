//! A provisional erasure's age in a followed space status (NOC-742): the
//! age counts from when this device first held the shred (RFC 0009, "Sync
//! and status"), so it grows with the clock while nothing else changes. A
//! follower of the status, the Rust SDK's `subscribe()` stream and the
//! bridge's watch that sends the browser its `spaceStatus` events, is told
//! of a new status when something in it changes besides the passing time:
//! a stream that yields a new status, or a watch that reports a change,
//! every time the clock moves keeps its follower busy for as long as the
//! erasure is provisional. In the browser that busy follower was the
//! worker's event pump, so the core answered the next `db.erase` after
//! seconds, or never.

use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use futures_core::Stream;

use crate::space::Space;
use crate::status::SpaceStatus;
use crate::tx::Create;
use crate::{Db, OpenOptions, Value};

/// A database of its own account, on the personal model, without a relay.
async fn open() -> Db {
    Db::open(OpenOptions::new(&crate::personal_write_tests::lock()).in_memory())
        .await
        .expect("the personal lock opens")
}

/// Writes a person into `space`: their object as `space` reads it.
async fn person(space: &Space, name: &str) -> crate::object::Object {
    let id = space
        .write(|tx| {
            tx.create_with(
                "projects",
                [("name", Value::from(name))],
                Create {
                    same_person_as: None,
                },
            )?;
            Ok(())
        })
        .await
        .unwrap()
        .ids[0];
    space.get("projects", id).await.unwrap().unwrap()
}

/// Erases the person of `object` with the device's own sign-off, which in
/// a space of one account makes the erasure provisional.
async fn erase(db: &Db, object: &crate::object::Object) {
    let request = db.erasure_request(object).await.unwrap();
    let signed = db.account().sign_off(&request).await.unwrap();
    let erased = db.erase(&request, &signed.sign_offs).await.unwrap();
    assert!(erased.shreds.iter().all(|shred| shred.provisional));
}

/// Polls `statuses` once, without waiting.
fn poll_once(
    statuses: &mut (impl Stream<Item = SpaceStatus> + Unpin),
) -> Poll<Option<SpaceStatus>> {
    Pin::new(statuses).poll_next(&mut Context::from_waker(Waker::noop()))
}

/// A wait long enough for the clock to move by whole milliseconds.
const CLOCK_MOVES: Duration = Duration::from_millis(20);

#[tokio::test(flavor = "multi_thread")]
async fn the_status_stream_yields_nothing_new_while_only_a_provisional_erasures_age_grows() {
    let db = open().await;
    let space = db.spaces().create().await.unwrap();
    let anna = person(&space, "Anna Schmidt").await;
    let ben = person(&space, "Ben Weber").await;
    erase(&db, &anna).await;
    let mut statuses = space.status().subscribe();
    let Poll::Ready(Some(first)) = poll_once(&mut statuses) else {
        panic!("the stream yields the status at once");
    };
    assert_eq!(first.provisional_erasures.len(), 1);

    tokio::time::sleep(CLOCK_MOVES).await;

    assert!(
        poll_once(&mut statuses).is_pending(),
        "only the erasure's age grew, so the stream has nothing new"
    );
    erase(&db, &ben).await;
    let Poll::Ready(Some(second)) = poll_once(&mut statuses) else {
        panic!("a second erasure is a new status");
    };
    assert_eq!(second.provisional_erasures.len(), 2);
    let oldest = second
        .provisional_erasures
        .iter()
        .map(|erasure| erasure.age)
        .max();
    assert!(
        oldest >= Some(CLOCK_MOVES),
        "a status the stream yields carries the age as of then"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_status_watch_of_the_bridge_sees_no_change_while_only_a_provisional_erasures_age_grows()
{
    let db = open().await;
    let space = db.spaces().create().await.unwrap();
    let anna = person(&space, "Anna Schmidt").await;
    let ben = person(&space, "Ben Weber").await;
    erase(&db, &anna).await;
    let (now, mut watch) = space.status().watch();
    assert_eq!(now.provisional_erasures.len(), 1);

    tokio::time::sleep(CLOCK_MOVES).await;

    assert!(
        !watch.changed(Waker::noop()),
        "only the erasure's age grew, so the watch sees no change"
    );
    assert_eq!(watch.take(), None, "and has no event to send");
    erase(&db, &ben).await;
    assert!(watch.changed(Waker::noop()), "a second erasure is a change");
    let second = watch.take().expect("the new status");
    assert_eq!(second.provisional_erasures.len(), 2);
}
