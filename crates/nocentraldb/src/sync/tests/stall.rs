//! A stalled connection (RFC 0007, "Liveness"; NOC-737): the network drops
//! every packet and closes nothing. A request the relay does not answer
//! within the answer bound is a lost connection: the database reports
//! itself offline, and reconnects once the network passes packets again.

use std::time::{Duration, Instant};

use super::super::session;
use super::support::*;
use crate::sync::Connection;
use crate::value::Value;

const ME: Who = 1;

/// Waits until the database reports `connection`, at most `within`, and
/// says how long that took.
async fn reaches(db: &crate::Db, connection: Connection, within: Duration) -> Duration {
    let start = Instant::now();
    while db.sync().current().connection != connection {
        assert!(
            start.elapsed() < within,
            "still {:?} after {within:?}, with {} unconfirmed",
            db.sync().current().connection,
            db.sync().current().unconfirmed,
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    start.elapsed()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stalled_connection_with_writes_in_flight_goes_offline_within_the_answer_bound_and_reconnects()
 {
    let relay = LocalRelay::start().await;
    let db = open(ME, &relay.url()).await;
    let own = db.spaces().create().await.unwrap();
    synced(&db).await;

    relay.proxy.stall();
    for n in 0..3 {
        own.write(|tx| {
            tx.create("tasks", [("title", Value::from(format!("stalled {n}")))])?;
            Ok(())
        })
        .await
        .unwrap();
    }
    reaches(
        &db,
        Connection::Offline,
        session::ANSWER + Duration::from_secs(2),
    )
    .await;

    relay.proxy.unstall();
    synced(&db).await;
    assert_eq!(db.sync().current().unconfirmed, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stalled_idle_connection_goes_offline_once_its_ping_goes_unanswered() {
    let relay = LocalRelay::start().await;
    let db = open(ME, &relay.url()).await;
    db.spaces().create().await.unwrap();
    synced(&db).await;

    relay.proxy.stall();
    reaches(
        &db,
        Connection::Offline,
        session::IDLE + session::ANSWER + Duration::from_secs(2),
    )
    .await;

    relay.proxy.unstall();
    synced(&db).await;
}
