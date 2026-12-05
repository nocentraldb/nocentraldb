//! Pairing requests in an order the relay may send them (NOC-801,
//! NOC-806): both relays list a follower before they send its `ok`, so a
//! live `pairing-request` can come before the follow's `ok`, and a request
//! the relay sends again after a replay can come twice. A scripted relay
//! sends exactly that, and the app sees one entry per request and no error.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use ncdb_core::cbor::{self, Value};
use ncdb_core::mailbox::{MailboxRecord, seal_request};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message as Frame;

use super::relay_support::{bytes, field, kind, message, uint};
use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::mailbox::IncomingPairing;
use crate::members::Invitation;

/// The laptop, the account's device that follows the mailbox.
const LAPTOP: Who = 1;

/// A request id, as the relay gives one.
const REQUEST: [u8; 16] = [0xa1; 16];

/// The id of a request that names another member than the one that
/// posted it.
const FORGED: [u8; 16] = [0xb2; 16];

/// When the relay says a request was posted, and until when it lives.
const POSTED_AT: u64 = 1_800_000_000_000;
const UNTIL: u64 = POSTED_AT + 600_000;

/// What the scripted relay sends once the device asks to follow the
/// mailbox, in this order. `Ok` is the follow's `ok`.
#[derive(Clone, Copy)]
enum Step {
    /// `pairing-request` of the new device's invitation, with this id.
    Request([u8; 16]),
    /// `pairing-request` of the new device's invitation, with this id,
    /// that names another member.
    Forged([u8; 16]),
    /// `ok` to `follow-mailbox`.
    Ok,
}

/// What the scripted relay saw: the ids of the requests the device
/// declined, in order.
type Declined = mpsc::UnboundedReceiver<[u8; 16]>;

/// A relay on a free local port that lets every member in, confirms every
/// push, answers every `answer-pairing` with `ok`, and answers
/// `follow-mailbox` with `script`, its requests sealed to the record the
/// device follows with.
async fn scripted(invitation: &Invitation, script: Vec<Step>) -> (String, Declined) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let url = format!("ws://{}", listener.local_addr().expect("an address"));
    let (declined, seen) = mpsc::unbounded_channel();
    let shared = Arc::new(Mutex::new(Script {
        invitation: invitation.bytes(),
        member: invitation.key.id().0,
        steps: script,
        declined,
    }));
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve(stream, shared.clone()));
        }
    });
    (url, seen)
}

type Ws = WebSocketStream<TcpStream>;
type Shared = Arc<Mutex<Script>>;

/// What the scripted relay sends, and where it reports a decline.
struct Script {
    /// The new device's invitation, which each request seals.
    invitation: Vec<u8>,
    /// The new device's member, which a request names.
    member: [u8; 32],
    steps: Vec<Step>,
    declined: mpsc::UnboundedSender<[u8; 16]>,
}

async fn send(ws: &mut Ws, value: &Value) -> Option<()> {
    let text = ncdb_relay::wire::to_text(&cbor::encode(value));
    ws.send(Frame::Text(text.into())).await.ok()
}

async fn recv(ws: &mut Ws) -> Option<Value> {
    loop {
        match ws.next().await? {
            Ok(Frame::Text(text)) => {
                return cbor::decode(&ncdb_relay::wire::from_text(&text)?).ok();
            }
            Ok(Frame::Ping(_) | Frame::Pong(_)) => {}
            _ => return None,
        }
    }
}

async fn serve(stream: TcpStream, shared: Shared) {
    let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };
    let _hello = recv(&mut ws).await;
    let limits = Value::Map(
        [(1, 23 * 1024), (2, 32), (3, 127 * 1024)]
            .into_iter()
            .map(|(k, v)| (cbor::Key::Unsigned(k), Value::Unsigned(v)))
            .collect(),
    );
    let challenge = message(
        "challenge",
        None,
        &[
            (3, Value::Unsigned(1)),
            (4, Value::Bytes(vec![0x5e; 16])),
            (5, Value::Bytes(vec![7; 32])),
            (6, limits),
        ],
    );
    send(&mut ws, &challenge).await;
    let _auth = recv(&mut ws).await;
    let welcome = message(
        "welcome",
        None,
        &[
            (3, Value::Bytes(vec![1; 32])),
            (4, Value::Bytes(vec![9; 16])),
            (5, Value::Array(Vec::new())),
        ],
    );
    send(&mut ws, &welcome).await;
    while let Some(request) = recv(&mut ws).await {
        let req = Some(uint(field(&request, 2)));
        let answers = match kind(&request) {
            "ping" => vec![message("pong", req, &[])],
            "push" => {
                let frames = match field(&request, 4) {
                    Value::Array(frames) => frames.len() as u64,
                    _ => 0,
                };
                let accepted = (1..=frames)
                    .map(|p| {
                        Value::Map(
                            [(cbor::Key::Unsigned(1), Value::Unsigned(p))]
                                .into_iter()
                                .collect(),
                        )
                    })
                    .collect();
                vec![message("pushed", req, &[(3, Value::Array(accepted))])]
            }
            "answer-pairing" => {
                let id: [u8; 16] = bytes(field(&request, 3)).try_into().expect("an id");
                let _ = shared.lock().unwrap().declined.send(id);
                vec![message("ok", req, &[])]
            }
            "follow-mailbox" => {
                let record = MailboxRecord::decode(bytes(field(&request, 4))).expect("a record");
                let script = shared.lock().unwrap();
                let sealed = seal_request(&record, &script.invitation).expect("sealed");
                script
                    .steps
                    .iter()
                    .map(|step| match *step {
                        Step::Request(id) => pairing_request(id, script.member, &sealed),
                        Step::Forged(id) => pairing_request(id, [0x77; 32], &sealed),
                        Step::Ok => message("ok", req, &[]),
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        for answer in answers {
            if send(&mut ws, &answer).await.is_none() {
                return;
            }
        }
    }
}

/// A live `pairing-request` from `member`.
fn pairing_request(id: [u8; 16], member: [u8; 32], sealed: &[u8]) -> Value {
    message(
        "pairing-request",
        None,
        &[
            (3, Value::Bytes(id.to_vec())),
            (4, Value::Bytes(member.to_vec())),
            (5, Value::Unsigned(POSTED_AT)),
            (6, Value::Unsigned(UNTIL)),
            (7, Value::Bytes(sealed.to_vec())),
        ],
    )
}

/// The invitation of a new database waiting to be paired.
async fn invitation() -> Invitation {
    let phone = Db::open(OpenOptions::new(LOCK).in_memory().pairing())
        .await
        .expect("the test lock opens");
    now(phone.invitation())
}

/// The laptop syncing with the relay at `url`, following the requests.
async fn following(url: &str) -> (Db, impl futures_core::Stream<Item = Vec<IncomingPairing>>) {
    let laptop = open(LAPTOP, url).await;
    let followed = laptop.account().pairing_requests().unwrap().subscribe();
    (laptop, followed)
}

/// Waits until the relay saw `count` declines, each of the forged
/// request. The device handles the relay's messages in order, so by then
/// it handled every message the relay sent before the last forged one.
async fn declined(seen: &mut Declined, count: usize) {
    for _ in 0..count {
        let id = tokio::time::timeout(Duration::from_secs(10), seen.recv())
            .await
            .expect("declined in time");
        assert_eq!(id, Some(FORGED));
    }
}

/// The requests the app sees now: one entry, of the new device.
fn one_entry(laptop: &Db, invitation: &Invitation) {
    let shown = laptop.account().pairing_requests().unwrap().current();
    assert_eq!(shown.len(), 1, "one entry for the request");
    assert_eq!(shown[0].fingerprint(), invitation.fingerprint());
    assert_eq!(laptop.sync().current().error, None, "no error");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_arrives_before_the_follows_ok_is_listed() {
    let invitation = invitation().await;
    let script = vec![Step::Request(REQUEST), Step::Ok, Step::Forged(FORGED)];
    let (url, mut seen) = scripted(&invitation, script).await;
    let (laptop, _followed) = following(&url).await;
    declined(&mut seen, 1).await;
    one_entry(&laptop, &invitation);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_the_relay_sends_twice_is_listed_once() {
    let invitation = invitation().await;
    let script = vec![
        Step::Request(REQUEST),
        Step::Forged(FORGED),
        Step::Ok,
        Step::Request(REQUEST),
        Step::Forged(FORGED),
    ];
    let (url, mut seen) = scripted(&invitation, script).await;
    let (laptop, _followed) = following(&url).await;
    // A forged request that comes twice is declined twice; the second
    // answer nobody reads, and neither surfaces to the app.
    declined(&mut seen, 2).await;
    one_entry(&laptop, &invitation);
}
