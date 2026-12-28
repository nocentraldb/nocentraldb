//! A relay from before RFC 0007 paged `person-keys` answers a space whose
//! records do not fit into one message with `too_large` (NOC-1025). The
//! SDK names the code in the sync status and goes on: the connection
//! stays, and the database's other writes still reach the relay. A
//! middleman in front of the relay answers every `person-keys` so and
//! forwards every other message as it is.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::middleman::{Act, Middleman, error, is};
use super::support::*;
use crate::Value;
use crate::sync::Connection;

const ME: Who = 1;

#[tokio::test(flavor = "multi_thread")]
async fn a_too_large_answer_to_person_keys_is_named_in_the_status_and_the_session_goes_on() {
    let relay = LocalRelay::start().await;
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    let old = Middleman::start(
        relay.url(),
        Arc::new(move |_, request| {
            if is(request, "person-keys") {
                counted.fetch_add(1, Ordering::SeqCst);
                return Act::Answer(error(request, "too_large"));
            }
            Act::Forward
        }),
        Arc::new(|_, answer| answer),
    )
    .await;
    let lock_json = crate::personal_write_tests::lock();
    let db = open_with(ME, &old.url(), &lock_json).await;
    let project = db.spaces().create().await.unwrap();
    project
        .write(|tx| {
            tx.create("projects", [("name", Value::from("Anna Schmidt"))])?;
            Ok(())
        })
        .await
        .unwrap();
    eventually("the relay was asked for the person keys", || {
        asked.load(Ordering::SeqCst) > 0
    })
    .await;
    eventually("the status names too_large", || {
        db.sync().current().error.as_deref() == Some("too_large")
    })
    .await;

    // The session goes on: a later write reaches the relay on the same
    // connection.
    let other = db.spaces().create().await.unwrap();
    other
        .write(|tx| {
            tx.create("projects", [("name", Value::from("Ben Weber"))])?;
            Ok(())
        })
        .await
        .unwrap();
    let status = synced(&db).await;
    assert_eq!(status.connection, Connection::Connected);
    assert_eq!(
        old.connections(),
        1,
        "the refusal did not end the connection"
    );
}
