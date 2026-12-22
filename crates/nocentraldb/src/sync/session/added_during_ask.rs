//! A space the member is added to while the session waits for an answer
//! (RFC 0007, "Subscribe"; NOC-1021): the relay's `added` arrives inside
//! `ask()`, after the round took its list of spaces. The session syncs the
//! space before it waits again, not at the next message, local write or
//! idle `ping`.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ncdb_core::cbor::{self, Value};
use tokio::sync::{oneshot, watch};

use super::super::tests::relay_support::{bytes, get, kind, uint};
use super::super::tests::support::{LocalRelay, Who, eventually, now, open, synced};
use super::super::transport::{self, Closed, Transport};
use super::Session;
use crate::members::{AddMember, Role};

const ADMIN: Who = 1;
const MEMBER: Who = 2;

/// What the connection saw after it let the held answer through.
#[derive(Debug, PartialEq)]
enum After {
    /// A request that names the added space.
    Added,
    /// A `ping`, sent once the session waited [`super::IDLE`].
    Ping,
    /// A message from the relay that answers no request sent since, which
    /// would have woken the session.
    Message(String),
}

/// The relay's connection, which holds back the answer to the first
/// `subscribe` until the relay sent `added`, so that `added` arrives while
/// the session waits for that answer.
struct Holding<T> {
    ws: T,
    /// Whether this connection holds the answer.
    hold: bool,
    /// The space the test adds the member to.
    space: [u8; 16],
    held_req: Option<u64>,
    held: Option<Vec<u8>>,
    /// Told when the answer is held: the test adds the member then.
    holding: Option<oneshot::Sender<()>>,
    added: bool,
    released: bool,
    /// The requests sent since the release, whose answers wake nothing.
    asked: BTreeSet<u64>,
    /// Told the first thing that happens after the release.
    after: Arc<Mutex<Option<oneshot::Sender<After>>>>,
}

impl<T> Holding<T> {
    fn saw(&self, after: After) {
        if self.released
            && let Some(tell) = self.after.lock().unwrap().take()
        {
            let _ = tell.send(after);
        }
    }
}

impl<T: Transport> Transport for Holding<T> {
    async fn send(&mut self, message: Vec<u8>) -> Result<(), Closed> {
        let request = cbor::decode(&message).expect("a request");
        if self.released
            && let Some(req) = get(&request, 2).map(uint)
        {
            self.asked.insert(req);
        }
        match kind(&request) {
            "ping" => self.saw(After::Ping),
            "subscribe" if self.hold && self.held_req.is_none() => {
                self.held_req = get(&request, 2).map(uint);
            }
            _ => {}
        }
        let space = get(&request, 3).and_then(|space| match space {
            Value::Bytes(space) => Some(space.clone()),
            _ => None,
        });
        if space.as_deref() == Some(&self.space[..]) {
            self.saw(After::Added);
        }
        self.ws.send(message).await
    }

    async fn recv(&mut self) -> Option<Vec<u8>> {
        if self.added
            && let Some(held) = self.held.take()
        {
            self.released = true;
            return Some(held);
        }
        loop {
            let message = self.ws.recv().await?;
            let value = cbor::decode(&message).expect("a message");
            if self.held.is_none()
                && !self.released
                && self.held_req.is_some()
                && get(&value, 2).map(uint) == self.held_req
            {
                self.held = Some(message);
                if let Some(holding) = self.holding.take() {
                    let _ = holding.send(());
                }
                continue;
            }
            if kind(&value) == "added" && get(&value, 3).map(bytes) == Some(&self.space[..]) {
                self.added = true;
            } else if !get(&value, 2).is_some_and(|req| self.asked.contains(&uint(req))) {
                self.saw(After::Message(kind(&value).to_owned()));
            }
            return Some(message);
        }
    }
}

impl<T> Holding<T> {
    /// The connection `ws` to the relay, which holds the answer when
    /// `hold` says so; and the receivers told when it holds the answer and
    /// what happened first after it let the answer through.
    fn to(
        ws: T,
        space: [u8; 16],
        hold: bool,
    ) -> (Self, oneshot::Receiver<()>, oneshot::Receiver<After>) {
        let (holding, held) = oneshot::channel();
        let (tell, after) = oneshot::channel();
        let ws = Holding {
            ws,
            hold,
            space,
            held_req: None,
            held: None,
            holding: Some(holding),
            added: false,
            released: false,
            asked: BTreeSet::new(),
            after: Arc::new(Mutex::new(Some(tell))),
        };
        (ws, held, after)
    }
}

/// Serves `session` until it ends, which the test does not expect: it
/// then fails with `ended`.
async fn serve<T: Transport>(mut session: Session<'_, T>, ended: &str) {
    let (_wake, mut wake) = watch::channel(());
    if session.authenticate().await.is_err() {
        panic!("the session did not authenticate");
    }
    let _ = session.serve(&mut wake).await;
    panic!("{ended}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_space_added_while_the_session_waits_for_an_answer_syncs_before_it_waits_again() {
    let relay = LocalRelay::start().await;
    let admin = open(ADMIN, &relay.url()).await;
    let project = now(admin.spaces().create()).unwrap();
    synced(&admin).await;
    let beta = project.id().0.0;

    // A relay nobody listens on: the member's own sync loop goes nowhere,
    // and the sessions below are the member's only connections.
    let member = open(MEMBER, "ws://127.0.0.1:9").await;
    now(member.spaces().create()).unwrap();
    let invitation = now(member.invitation());
    let weak = Arc::downgrade(&**member.inner);

    // A first session creates the member's spaces on the relay, so that
    // the relay's `added` for them does not come during the second.
    let ws = transport::connect(&relay.url())
        .await
        .expect("a connection");
    let (ws, _, _) = Holding::to(ws, beta, false);
    tokio::select! {
        () = serve(
            Session::new(ws, &weak),
            "the first session ended before the member's spaces were on the relay",
        ) => unreachable!(),
        () = eventually("the member's spaces are on the relay", || {
            member.sync().current().unconfirmed == 0
        }) => {}
    }

    let ws = transport::connect(&relay.url())
        .await
        .expect("a connection");
    let (ws, held, after) = Holding::to(ws, beta, true);
    let add = async {
        held.await.expect("the session subscribed");
        let writer = AddMember {
            role: Role::Writer,
            fingerprint: None,
        };
        project.members().add(&invitation, writer).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), after)
            .await
            .expect("the session went on")
            .expect("told")
    };
    let first = tokio::select! {
        () = serve(
            Session::new(ws, &weak),
            "the relay's `added` did not arrive within ANSWER of the held request, \
             so the session lost the connection",
        ) => unreachable!(),
        first = add => first,
    };
    assert_eq!(first, After::Added, "the added space waited");
}
