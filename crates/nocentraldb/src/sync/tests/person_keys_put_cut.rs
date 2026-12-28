//! A put of many person-key records that a lost connection cuts between
//! two requests (NOC-1025): the records of the request the relay answered
//! are done, and every other record still waits, to be put on the next
//! connection. A middleman in front of the relay closes the connection
//! in place of the second `put-person-keys` request of the one connection
//! it lets through, and every connection before and after it until the
//! test opens the way.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use ncdb_core::cbor::Value as Cbor;

use super::middleman::{Act, Middleman, field, is};
use super::support::*;
use crate::Value;
use crate::db::{Db, lock};

const ME: Who = 1;
/// More persons than fit into one request.
const PERSONS: usize = 300;

/// Every connection is closed.
const CLOSED: u8 = 0;
/// The next connection is let through, up to its second put.
const CUT: u8 = 1;
/// Every request goes through.
const OPEN: u8 = 2;

/// The person-key ids of the records `db` still waits to put.
fn waiting(db: &Db) -> BTreeSet<[u8; 16]> {
    lock(&db.inner)
        .view
        .waiting_person_key_records()
        .unwrap()
        .into_iter()
        .map(|(_, record)| record.person_key)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_put_cut_between_two_requests_keeps_every_record_the_relay_did_not_answer() {
    let relay = LocalRelay::start().await;
    let phase = Arc::new(AtomicU8::new(CLOSED));
    // The connection let through, and the records it forwarded.
    let through = Arc::new(AtomicUsize::new(usize::MAX));
    let puts = Arc::new(AtomicUsize::new(0));
    let forwarded = Arc::new(std::sync::Mutex::new(BTreeSet::<[u8; 16]>::new()));
    let (seen, gate, sent, let_through) = (
        puts.clone(),
        phase.clone(),
        forwarded.clone(),
        through.clone(),
    );
    let middleman = Middleman::start(
        relay.url(),
        Arc::new(move |n, request| match gate.load(Ordering::SeqCst) {
            OPEN => Act::Forward,
            CUT if let_through
                .compare_exchange(usize::MAX, n, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
                || let_through.load(Ordering::SeqCst) == n =>
            {
                if !is(request, "put-person-keys") {
                    return Act::Forward;
                }
                if seen.fetch_add(1, Ordering::SeqCst) == 0 {
                    if let Some(Cbor::Array(records)) = field(request, 4) {
                        let mut sent = sent.lock().unwrap();
                        for record in records {
                            if let Some(Cbor::Bytes(id)) = field(record, 1) {
                                sent.insert(id.as_slice().try_into().unwrap());
                            }
                        }
                    }
                    return Act::Forward;
                }
                gate.store(CLOSED, Ordering::SeqCst);
                Act::Close
            }
            _ => Act::Close,
        }),
        Arc::new(|_, answer| answer),
    )
    .await;
    let lock_json = crate::personal_write_tests::lock();
    let db = open_with(ME, &middleman.url(), &lock_json).await;
    let project = db.spaces().create().await.unwrap();
    project
        .write(|tx| {
            for n in 0..PERSONS {
                tx.create("projects", [("name", Value::from(format!("Person {n}")))])?;
            }
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        waiting(&db).len(),
        PERSONS,
        "every record waits while offline"
    );

    phase.store(CUT, Ordering::SeqCst);
    db.sync().network_returned();
    eventually("the connection was cut at its second put", || {
        puts.load(Ordering::SeqCst) >= 2
    })
    .await;
    let forwarded = forwarded.lock().unwrap().clone();
    assert!(!forwarded.is_empty() && forwarded.len() < PERSONS);
    eventually("the relay answered the first request", || {
        let stored = now_relay(&relay, project.id().0);
        stored == forwarded
    })
    .await;
    let still = waiting(&db);
    assert!(
        still.is_disjoint(&forwarded),
        "the answered records are done"
    );
    assert_eq!(
        still.len() + forwarded.len(),
        PERSONS,
        "every other record waits"
    );

    phase.store(OPEN, Ordering::SeqCst);
    db.sync().network_returned();
    eventually("every record reaches the relay", || waiting(&db).is_empty()).await;
    assert_eq!(now_relay(&relay, project.id().0).len(), PERSONS);
}

/// The person-key ids the relay stores in `space`.
fn now_relay(relay: &LocalRelay, space: ncdb_core::ids::SpaceId) -> BTreeSet<[u8; 16]> {
    let store = ncdb_relay::sqlite::SqliteStore::open(&relay.dir.database()).expect("the store");
    use ncdb_relay::store::RelayStore;
    ncdb_relay::conformance::block_on(store.person_keys(space))
        .expect("the records")
        .into_iter()
        .map(|record| record.id.0)
        .collect()
}
