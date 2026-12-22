//! A request whose send cannot complete, as on a TCP connection whose
//! peer stopped acknowledging once the send buffer is full, counts against
//! the same answer bound as its answer (RFC 0007, "Liveness"; NOC-737): no
//! more than [`ANSWER`] passes between the start of a send and the end of
//! the session, whether the send or the answer holds it up.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use super::super::tests::support::{Who, open};
use super::super::time::{self, Instant};
use super::super::transport::{Closed, Transport};
use super::upload::Retries;
use super::{ANSWER, End, Session};

const ME: Who = 1;

/// A connection that takes `send` long to send each message and never
/// gets an answer.
struct Stalled {
    send: Option<Duration>,
}

impl Transport for Stalled {
    async fn send(&mut self, _message: Vec<u8>) -> Result<(), Closed> {
        match self.send {
            Some(send) => time::sleep(send).await,
            None => std::future::pending().await,
        }
        Ok(())
    }

    async fn recv(&mut self) -> Option<Vec<u8>> {
        std::future::pending().await
    }
}

/// A session over `ws` for a database that syncs with nothing, and how
/// long one request on it took to end it.
async fn request(ws: Stalled) -> (Result<(), End>, Duration) {
    // A relay nobody listens on: the database's own sync loop goes
    // nowhere, and this session is the only one that sends.
    let db = open(ME, "ws://127.0.0.1:9").await;
    let weak = Arc::downgrade(&**db.inner);
    let mut session = Session {
        ws,
        db: &weak,
        epoch: [0; 16],
        next_req: 0,
        subscriptions: BTreeMap::new(),
        subscribed: BTreeSet::new(),
        gaps: BTreeSet::new(),
        progress: false,
        refetch: BTreeMap::new(),
        uploads: Retries::default(),
        files: super::files::FileUploads::default(),
        due: Instant::now(),
        mailbox: super::mailbox::Mailbox::default(),
        not_admitted: Default::default(),
    };
    let start = Instant::now();
    let req = session.req();
    let ended = async {
        session.send(super::wire::ping(req)).await?;
        session.ask(req).await.map(|_| ())
    };
    let ended = tokio::time::timeout(ANSWER * 3, ended)
        .await
        .expect("the request ended the session");
    (ended, start.elapsed())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_send_that_never_completes_is_a_lost_connection_within_the_answer_bound() {
    let (ended, took) = request(Stalled { send: None }).await;
    assert!(
        matches!(ended, Err(End::Lost { .. })),
        "the session went on"
    );
    assert!(
        took < ANSWER + Duration::from_secs(1),
        "lost only after {took:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_send_and_its_answer_share_one_answer_bound() {
    let (ended, took) = request(Stalled {
        send: Some(ANSWER * 3 / 5),
    })
    .await;
    assert!(
        matches!(ended, Err(End::Lost { .. })),
        "the session went on"
    );
    assert!(
        took < ANSWER + Duration::from_secs(1),
        "lost only after {took:?}"
    );
}
