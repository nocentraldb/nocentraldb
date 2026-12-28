//! One member's connection (RFC 0007, "Opening a connection"): hello,
//! challenge, auth, welcome, then requests until either side closes. Every
//! check goes through the relay core; this module only reads and writes
//! messages.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_relay::store::file::FileTokenUrls;
use ncdb_relay::store::pairing::PairingStore;
use ncdb_relay::store::{TokenUrls, UploadId};
use ncdb_relay::{ErrorCode, PushFrame, Pushed, Relay, auth};
use tokio::net::TcpStream;
use tokio::sync::{OwnedSemaphorePermit, mpsc};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::http::{UPLOADS, hex};
use crate::hub::Hub;
use crate::wire::{self, Cursor, Frame, Malformed, Request};
use crate::{MAX_FRAME, MAX_MESSAGE, MAX_PUSH, QUEUE, VERSIONS};
use crate::{http, page, subscription};

mod file;
mod pairing;

/// The most entries the server reads for one page of a pull; a page holds
/// fewer when they do not fit into one message.
pub(crate) const PAGE: u64 = 256;

/// What every connection of one server shares.
pub(crate) struct Shared<S> {
    pub relay: Arc<Relay<S>>,
    pub relay_id: [u8; 16],
    /// Where the upload and download URLs start: scheme, host and port.
    pub base_url: Arc<str>,
    pub hub: Hub,
    /// How long writing one message may make no progress.
    pub write_timeout: std::time::Duration,
    /// How long each step of the opening handshake may take.
    pub handshake_timeout: std::time::Duration,
}

/// What the writer task sends: a message, or a close after the messages
/// before it.
pub(crate) enum Out {
    Message(Vec<u8>),
    Close,
}

/// Where a connection stands in its opening.
enum State {
    /// Waiting for `hello`.
    Hello,
    /// Waiting for `auth` to this nonce.
    Auth { nonce: [u8; 32] },
    /// Acting as this member, listed in the hub under this id.
    Member(MemberId, u64),
}

/// Serves one TCP connection until it closes.
///
/// Its outgoing queue holds at most [`QUEUE`] messages: whoever produces a
/// message waits for room, so a subscription reads the log only as fast as
/// the member takes its entries. When writing one message makes no
/// progress for the server's write timeout, the writer gives up and the
/// connection closes (RFC 0007, "Liveness"); the member resumes from its
/// cursors. Each step of the opening (the WebSocket upgrade, `hello`, and
/// `auth` after the challenge) closes the connection once it takes longer
/// than the server's handshake timeout, counted from the step's start, so
/// a peer that stops halfway holds no task for long.
///
/// `handshake` is the connection's place among the server's handshakes; it
/// is given back when the member is sent `welcome`.
pub(crate) async fn serve<S: TokenUrls + PairingStore + FileTokenUrls + 'static>(
    stream: TcpStream,
    shared: Arc<Shared<S>>,
    handshake: OwnedSemaphorePermit,
) {
    // Each message travels as base64 in one text frame (RFC 0007,
    // "Transport and encoding"; NOC-338).
    let config = WebSocketConfig::default()
        .max_message_size(Some(ncdb_relay::wire::MAX_TEXT))
        .max_frame_size(Some(ncdb_relay::wire::MAX_TEXT));
    let step_timeout = shared.handshake_timeout;
    let Some(stream) = http::route(stream, &shared).await else {
        return;
    };
    let upgrade = tokio_tungstenite::accept_async_with_config(stream, Some(config));
    let Ok(Ok(ws)) = tokio::time::timeout(step_timeout, upgrade).await else {
        return;
    };
    let (mut sink, mut incoming) = ws.split();
    let (out, mut outgoing) = mpsc::channel::<Out>(QUEUE);
    let timeout = shared.write_timeout;
    let mut writer = tokio::spawn(async move {
        while let Some(next) = outgoing.recv().await {
            match next {
                Out::Message(bytes) => {
                    let text = ncdb_relay::wire::to_text(&bytes);
                    let sent = sink.send(Message::Text(text.into()));
                    if !matches!(tokio::time::timeout(timeout, sent).await, Ok(Ok(()))) {
                        return;
                    }
                }
                Out::Close => {
                    let _ = tokio::time::timeout(timeout, sink.close()).await;
                    return;
                }
            }
        }
    });
    let mut connection = Connection {
        shared,
        out,
        state: State::Hello,
        handshake: Some(handshake),
        subscriptions: HashMap::new(),
        following: None,
    };
    let mut writing = true;
    // The deadline of the current step of the opening, none once the
    // connection acts as a member.
    let mut step = connection.step();
    let mut deadline = Some(Instant::now() + step_timeout);
    loop {
        let message = tokio::select! {
            message = incoming.next() => message,
            _ = &mut writer => {
                writing = false;
                break;
            }
            () = expires(deadline) => break,
        };
        let open = match message {
            Some(Ok(Message::Text(text))) => match ncdb_relay::wire::from_text(&text) {
                Some(bytes) => connection.receive(&bytes).await,
                None => connection.malformed(Malformed { req: None }).await,
            },
            // A binary frame is no message of RFC 0007 since NOC-338.
            Some(Ok(Message::Binary(_))) => connection.malformed(Malformed { req: None }).await,
            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => false,
            Some(Ok(_)) => true,
        };
        if !open {
            break;
        }
        if connection.step() != step {
            step = connection.step();
            deadline = (step != Step::Member).then(|| Instant::now() + step_timeout);
        }
    }
    let out = connection.out.clone();
    drop(connection);
    if writing {
        let _ = out.send(Out::Close).await;
        drop(out);
        let _ = writer.await;
    }
}

/// Waits until `deadline`, or forever when there is none.
async fn expires(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// The steps of a connection's opening, without their data.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Hello,
    Auth,
    Member,
}

struct Connection<S> {
    shared: Arc<Shared<S>>,
    out: mpsc::Sender<Out>,
    state: State,
    /// The connection's place among the server's handshakes, until its
    /// member is sent `welcome`.
    handshake: Option<OwnedSemaphorePermit>,
    /// The running subscription of each space: a subscription lives as
    /// long as its connection.
    subscriptions: HashMap<SpaceId, JoinHandle<()>>,
    /// The account whose pairing mailbox the connection follows, if any
    /// (RFC 0019, "Who reads and who posts"): it lasts as long as the
    /// connection, as a subscription does, or until `unfollow-mailbox`.
    following: Option<[u8; 32]>,
}

impl<S> Drop for Connection<S> {
    fn drop(&mut self) {
        self.subscriptions.values().for_each(JoinHandle::abort);
        if let State::Member(member, id) = self.state {
            self.shared.hub.unlist(member, id);
            if let Some(identity) = self.following {
                self.shared.hub.unfollow(identity, id);
            }
        }
    }
}

impl<S: TokenUrls + PairingStore + FileTokenUrls + 'static> Connection<S> {
    /// The step of the opening this connection stands at.
    fn step(&self) -> Step {
        match self.state {
            State::Hello => Step::Hello,
            State::Auth { .. } => Step::Auth,
            State::Member(..) => Step::Member,
        }
    }

    /// Queues a message, waiting for room in the queue.
    async fn send(&self, bytes: Vec<u8>) {
        let _ = self.out.send(Out::Message(bytes)).await;
    }

    /// Answers an error and keeps the connection open.
    async fn fail(&self, req: Option<u64>, code: ErrorCode) -> bool {
        self.send(wire::error(req, code)).await;
        true
    }

    /// Answers an error and closes the connection.
    async fn refuse(&self, req: Option<u64>, code: ErrorCode) -> bool {
        self.send(wire::error(req, code)).await;
        false
    }

    /// Sends an answer, or the error of the relay core. An answer that does
    /// not fit into one message is `too_large`: the pages of `keys` and
    /// `person-keys` hold at least one entry or record, however large.
    async fn answer(&self, req: u64, answer: Result<Vec<u8>, ErrorCode>) -> bool {
        match answer {
            Ok(bytes) if bytes.len() <= MAX_MESSAGE => {
                self.send(bytes).await;
                true
            }
            Ok(_) => self.fail(Some(req), ErrorCode::TooLarge).await,
            Err(code) => self.fail(Some(req), code).await,
        }
    }

    async fn malformed(&self, malformed: Malformed) -> bool {
        match self.state {
            State::Member(..) => self.fail(malformed.req, ErrorCode::Malformed).await,
            _ => self.refuse(malformed.req, ErrorCode::Unauthenticated).await,
        }
    }

    /// Handles one message; false when the connection closes.
    async fn receive(&mut self, bytes: &[u8]) -> bool {
        let request = match wire::decode(bytes) {
            Ok(request) => request,
            Err(malformed) => return self.malformed(malformed).await,
        };
        match (&self.state, request) {
            (State::Hello, Request::Hello { versions }) => self.hello(&versions).await,
            (State::Auth { nonce }, Request::Auth { key, signature }) => {
                match auth::verify(&self.shared.relay_id, nonce, &key, &signature) {
                    Ok(member) => self.welcome(member).await,
                    Err(code) => self.refuse(None, code).await,
                }
            }
            (State::Member(member, id), request) => {
                let (member, id) = (*member, *id);
                self.request(member, id, request).await
            }
            (_, request) => self.refuse(request.req(), ErrorCode::Unauthenticated).await,
        }
    }

    /// Answers `hello` with a challenge, or refuses a member that speaks
    /// none of this server's versions.
    async fn hello(&mut self, versions: &[u64]) -> bool {
        let Some(version) = VERSIONS.into_iter().rev().find(|v| versions.contains(v)) else {
            return self.refuse(None, ErrorCode::UnsupportedVersion).await;
        };
        let mut nonce = [0u8; 32];
        if getrandom::fill(&mut nonce).is_err() {
            return self.refuse(None, ErrorCode::Unavailable).await;
        }
        let limits = [MAX_MESSAGE, MAX_PUSH, MAX_FRAME];
        let relay_id = &self.shared.relay_id;
        self.send(wire::challenge(version, relay_id, &nonce, limits))
            .await;
        self.state = State::Auth { nonce };
        true
    }

    /// A request of an authenticated member, on the connection listed in
    /// the hub as `id`.
    async fn request(&mut self, member: MemberId, id: u64, request: Request) -> bool {
        let relay = self.shared.relay.clone();
        match request {
            Request::Push { req, space, frames } => {
                let (results, added) = push(relay, member, space, frames).await;
                self.send(wire::pushed(req, &results)).await;
                if added.contains(&member) {
                    self.send(wire::added(space)).await;
                }
                self.shared.hub.added(space, &added, id);
                let appended = results.iter().filter_map(|result| match result {
                    Pushed::Accepted(position) => Some(*position),
                    _ => None,
                });
                if let Some(head) = appended.max() {
                    self.shared.hub.appended(space, head);
                }
                true
            }
            Request::Pull(cursor) => {
                let limit = u32::try_from(cursor.limit.min(PAGE)).unwrap_or(u32::MAX);
                let Cursor {
                    req,
                    space,
                    epoch,
                    after,
                    ..
                } = cursor;
                let base_url = self.shared.base_url.clone();
                let pulled = page::read(
                    relay,
                    base_url,
                    member,
                    Some(req),
                    space,
                    epoch,
                    after,
                    u64::from(limit),
                )
                .await;
                match pulled {
                    Ok(page) => {
                        self.send(page.bytes).await;
                        true
                    }
                    Err(code) => {
                        let refused = page::refusal(
                            self.shared.relay.clone(),
                            member,
                            Some(req),
                            space,
                            code,
                        )
                        .await;
                        self.send(refused).await;
                        true
                    }
                }
            }
            Request::Subscribe(cursor) => {
                let space = cursor.space;
                let head = self.shared.hub.watch(space);
                let base_url = self.shared.base_url.clone();
                let out = self.out.clone();
                let running = subscription::spawn(relay, base_url, member, cursor, head, out);
                if let Some(previous) = self.subscriptions.insert(space, running) {
                    previous.abort();
                }
                true
            }
            Request::Unsubscribe { space, .. } => {
                if let Some(running) = self.subscriptions.remove(&space) {
                    running.abort();
                }
                true
            }
            Request::Upload { req, space, size } => {
                let begun =
                    blocking(async move { relay.begin_upload(member, space, size).await }).await;
                let base_url = &self.shared.base_url;
                let answer = begun.map(|(id, token)| {
                    wire::upload(req, &id.0, &format!("{base_url}{UPLOADS}{}", hex(&token)))
                });
                self.answer(req, answer).await
            }
            Request::Keys {
                req,
                space,
                epoch,
                after,
            } => {
                let base_url = self.shared.base_url.clone();
                let keys = page::keys(relay, base_url, member, space, epoch, after).await;
                let answer = keys.map(|keys| wire::keys(req, space, &keys));
                self.answer(req, answer).await
            }
            Request::PersonKeys { req, space, after } => {
                let page =
                    blocking(async move { relay.person_keys_page(member, space, after).await })
                        .await;
                let answer =
                    page.map(|page| wire::person_keys(req, space, &page.records, page.next));
                self.answer(req, answer).await
            }
            Request::PutPersonKeys {
                req,
                space,
                records,
            } => {
                let put =
                    blocking(async move { relay.put_person_keys(member, space, records).await })
                        .await;
                self.answer(req, put.map(|()| wire::ok(req))).await
            }
            Request::Admit { req, admission } => {
                let relay_id = self.shared.relay_id;
                let admitted =
                    blocking(async move { relay.admit(&relay_id, &admission).await }).await;
                self.answer(req, admitted.map(|()| wire::ok(req))).await
            }
            Request::Ping { req } => {
                self.send(wire::pong(req)).await;
                true
            }
            Request::Pairing(request) => {
                self.pairing(member, id, request).await;
                true
            }
            Request::File(request) => self.file(member, request).await,
            Request::Hello { .. } | Request::Auth { .. } => {
                self.fail(None, ErrorCode::Malformed).await
            }
        }
    }

    /// The connection acts as `member` from now on. It is listed in the
    /// hub only once `welcome` is queued, so `welcome` is the first message
    /// its member gets. The member's spaces are read again after the
    /// listing: a space the member was added to between the first read and
    /// the listing, whose push found no connection to tell, comes as
    /// `added`. A space added right after the listing may come twice; the
    /// member ignores the second.
    async fn welcome(&mut self, member: MemberId) -> bool {
        let relay = self.shared.relay.clone();
        let read = blocking(async move {
            let epoch = relay.store().epoch().await?;
            let spaces = relay.store().members_of(member).await?;
            Ok::<_, ncdb_relay::store::StoreError>((epoch, spaces))
        })
        .await;
        let Ok((epoch, spaces)) = read else {
            return self.refuse(None, ErrorCode::Unavailable).await;
        };
        #[cfg(test)]
        crate::hold::at_read(member).await;
        let welcomed: Vec<[u8; 16]> = spaces.iter().map(|s| s.0).collect();
        self.handshake = None;
        self.send(wire::welcome(&member.0, &epoch.0, &welcomed))
            .await;
        let id = self.shared.hub.list(member, self.out.clone());
        self.state = State::Member(member, id);
        let relay = self.shared.relay.clone();
        let again = blocking(async move { relay.store().members_of(member).await }).await;
        let Ok(again) = again else {
            return self.refuse(None, ErrorCode::Unavailable).await;
        };
        for space in again.into_iter().filter(|space| !spaces.contains(space)) {
            self.send(wire::added(space)).await;
        }
        true
    }
}

/// The results of a push, and the members it made current: the relay core
/// checks and appends the frames, in order, each inline or taken from its
/// upload (RFC 0007, "Large changes"). An upload id that is not 16 bytes
/// names no upload: malformed.
async fn push<S: TokenUrls + 'static>(
    relay: Arc<Relay<S>>,
    member: MemberId,
    space: SpaceId,
    frames: Vec<Frame>,
) -> (Vec<Pushed>, Vec<MemberId>) {
    let frames = frames
        .into_iter()
        .map(|frame| match frame {
            Frame::Change(bytes) => PushFrame::Bytes(bytes),
            Frame::Upload(id) => match <[u8; 16]>::try_from(id) {
                Ok(id) => PushFrame::Upload(UploadId(id)),
                // An empty frame is malformed too: it decodes to no change.
                Err(_) => PushFrame::Bytes(Vec::new()),
            },
        })
        .collect();
    let checked = blocking(async move { relay.push_frames(member, space, frames).await }).await;
    (checked.results, checked.added)
}

/// Runs a future of the relay core on a thread that may block: the SQLite
/// backend blocks the thread that polls it (`ncdb_relay::sqlite`).
pub(crate) async fn blocking<T, F>(future: F) -> T
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    let handle = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || handle.block_on(future))
        .await
        .expect("a relay call does not panic")
}
