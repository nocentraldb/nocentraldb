//! The handler of one invocation: an API Gateway WebSocket event in, the
//! relay core's answers out through the connection API. It checks nothing
//! itself: every request goes through [`ncdb_relay::Relay`], and the
//! signed challenge through [`ncdb_relay::auth`], as in the WebSocket
//! server. What the server holds in a connection's task, the step of its
//! opening, its subscriptions and the pairing mailbox it follows, lives in
//! [`Connections`] between invocations. `pairing` answers the requests of
//! an account's pairing mailbox (RFC 0019).

use std::time::Instant;

use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_relay::store::file::FileStore;
use ncdb_relay::store::pairing::PairingStore;
use ncdb_relay::store::{Entry, FileId, RelayStore, Token, UploadId};
use ncdb_relay::wire::{self, Cursor, Frame, MAX_MESSAGE, MAX_PUSH, Request, VERSIONS};
use ncdb_relay::{ErrorCode, GrantedPart, PushFrame, Pushed, Relay, auth, page};

use crate::connections::{
    Connection, ConnectionApi, Connections, MAX_CONNECTION_AGE, Posted, Stage, Subscription,
};
use crate::event::{Body, Event, Route};
use crate::log::Line;

/// The most entries one page of a pull or a subscription reads, as in the
/// WebSocket server.
pub const PAGE: u64 = 256;

/// How many positions of the log one answer to `keys` reads at most. On
/// DynamoDB the `Query` reads, and bills, every item of the range before it
/// drops the sealed ones, about 1,000 items of 1 KiB per 1 MB page, so this
/// bound keeps one answer to about ten `Query` pages, well inside one
/// invocation's time (RFC 0007, "Joining a space"; NOC-658).
pub const KEYS_SPAN: u64 = 10_000;

/// How the deployment makes the URLs of large changes (RFC 0007, "Large
/// changes"): presigned S3 URLs on AWS (`s3::S3Urls`), the harness's own
/// listener and the core's tokens in tests. Its futures are `Send`.
///
/// It is generic over the backend `S`: the harness's URLs need a backend
/// with [`TokenUrls`](ncdb_relay::store::TokenUrls), S3's URLs any
/// backend (NOC-303).
pub trait Urls<S: RelayStore>: Send + Sync {
    /// The URL the frame of the upload `id`, of `size` bytes, goes to; the
    /// relay core gave it `token`, which a deployment that serves uploads
    /// itself puts in the URL.
    fn upload(
        &self,
        id: UploadId,
        token: Token,
        size: u64,
    ) -> impl Future<Output = Result<String, ErrorCode>> + Send;

    /// The URL `entry` of `space` downloads from; `relay` hands out a
    /// download token where the deployment serves downloads itself.
    fn download(
        &self,
        relay: &Relay<S>,
        space: SpaceId,
        entry: &Entry,
    ) -> impl Future<Output = Result<String, ErrorCode>> + Send;
}

/// How the deployment makes the URLs of stored files (RFC 0007, "Stored
/// files"): presigned S3 URLs into the upload's multipart upload and of the
/// committed file on AWS (`s3::S3Urls`). Its futures are `Send`.
pub trait FileUrls<S>: Send + Sync {
    /// The URLs that take `parts` of the upload of `id` into `space`'s
    /// store, in order, each part's size and SHA-256 hash fixed; the relay
    /// core gave each part a token, which a deployment that serves parts
    /// itself puts in the URL.
    fn parts(
        &self,
        relay: &Relay<S>,
        space: SpaceId,
        id: FileId,
        parts: &[GrantedPart],
    ) -> impl Future<Output = Result<Vec<String>, ErrorCode>> + Send;

    /// The URL that serves the committed file `id` of `space`, with the
    /// token the relay core gave for it.
    fn file(
        &self,
        relay: &Relay<S>,
        space: SpaceId,
        id: FileId,
        token: Token,
    ) -> impl Future<Output = Result<String, ErrorCode>> + Send;
}

/// A page's download URLs, through the deployment's [`Urls`].
struct Through<'a, S, U> {
    relay: &'a Relay<S>,
    urls: &'a U,
}

impl<S: RelayStore, U: Urls<S>> page::Downloads for Through<'_, S, U> {
    fn url(
        &self,
        space: SpaceId,
        entry: &Entry,
    ) -> impl Future<Output = Result<String, ErrorCode>> + Send {
        self.urls.download(self.relay, space, entry)
    }
}

/// The relay as one Lambda function: the relay core over a backend `S`,
/// the open connections `C`, and the connection API `A`.
pub struct Handler<S, C, A, U> {
    relay: Relay<S>,
    relay_id: [u8; 16],
    connections: C,
    api: A,
    urls: U,
}

/// The invocation's state: the event's connection, and its log line.
struct Call<'a> {
    id: &'a str,
    line: Line,
}

impl<S, C, A, U> Handler<S, C, A, U>
where
    S: PairingStore + FileStore,
    C: Connections,
    A: ConnectionApi,
    U: Urls<S> + FileUrls<S>,
{
    /// A handler over `relay`, whose deployment has the stable id
    /// `relay_id`.
    pub fn new(relay: Relay<S>, relay_id: [u8; 16], connections: C, api: A, urls: U) -> Self {
        Handler {
            relay,
            relay_id,
            connections,
            api,
            urls,
        }
    }

    /// The relay core.
    pub fn relay(&self) -> &Relay<S> {
        &self.relay
    }

    /// The open connections.
    pub fn connections(&self) -> &C {
        &self.connections
    }

    /// The connection API.
    pub fn api(&self) -> &A {
        &self.api
    }

    /// The download URLs of pages, through the deployment's [`Urls`].
    fn downloads(&self) -> Through<'_, S, U> {
        Through {
            relay: &self.relay,
            urls: &self.urls,
        }
    }

    /// Handles one event; its log line.
    pub async fn handle(&self, event: Event) -> Line {
        let started = Instant::now();
        let mut call = Call {
            id: &event.connection,
            line: Line::new(event.route, &event.connection, event.at),
        };
        call.line.bytes_in = event.body.len();
        match event.route {
            Route::Connect => {
                let connection = Connection {
                    stage: Stage::Hello,
                    connected_at: event.connected_at,
                    expires_at: event.connected_at.saturating_add(MAX_CONNECTION_AGE),
                };
                if self.connections.put(call.id, connection).await.is_err() {
                    call.line.codes.push(ErrorCode::Unavailable);
                }
            }
            Route::Disconnect => {
                if self.connections.remove(call.id).await.is_err() {
                    call.line.codes.push(ErrorCode::Unavailable);
                }
            }
            Route::Message => self.message(&mut call, event.body).await,
        }
        call.line.ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        call.line
    }

    /// Posts `bytes` to `id`; a gone connection is forgotten.
    async fn post_to(&self, call: &mut Call<'_>, id: &str, bytes: Vec<u8>) -> bool {
        debug_assert!(bytes.len() <= MAX_MESSAGE);
        let len = bytes.len();
        // The base64 of the message, as the member reads it from a text
        // frame (RFC 0007, "Transport and encoding"; NOC-338).
        let text = wire::to_text(&bytes).into_bytes();
        match self.api.post(id, text).await {
            Ok(Posted::Sent) => {
                call.line.posts += 1;
                call.line.bytes_out += len;
                true
            }
            Ok(Posted::Gone) => {
                let _ = self.connections.remove(id).await;
                false
            }
            Err(_) => false,
        }
    }

    /// Posts `bytes` to the event's own connection.
    async fn send(&self, call: &mut Call<'_>, bytes: Vec<u8>) {
        let id = call.id;
        self.post_to(call, id, bytes).await;
    }

    /// Sends an error and keeps the connection open.
    async fn fail(&self, call: &mut Call<'_>, req: Option<u64>, code: ErrorCode) {
        call.line.codes.push(code);
        self.send(call, wire::error(req, code)).await;
    }

    /// Sends the error that refuses `member` a read of `space`, and keeps
    /// the connection open: for a removed member, it carries the control
    /// change that removed it (RFC 0007, "The errors").
    async fn refuse_read(
        &self,
        call: &mut Call<'_>,
        member: MemberId,
        req: Option<u64>,
        space: SpaceId,
        code: ErrorCode,
    ) {
        call.line.codes.push(code);
        let refused = page::refusal(&self.relay, member, req, space, code).await;
        self.send(call, refused).await;
    }

    /// Sends an error and closes the connection.
    async fn refuse(&self, call: &mut Call<'_>, req: Option<u64>, code: ErrorCode) {
        self.fail(call, req, code).await;
        let _ = self.api.close(call.id).await;
        let _ = self.connections.remove(call.id).await;
    }

    /// Sends an answer, or the relay core's error. An answer that does not
    /// fit into one message is `too_large`: the pages of `keys` and
    /// `person-keys` hold at least one entry or record, however large.
    async fn answer(&self, call: &mut Call<'_>, req: u64, answer: Result<Vec<u8>, ErrorCode>) {
        match answer {
            Ok(bytes) if bytes.len() <= MAX_MESSAGE => self.send(call, bytes).await,
            Ok(_) => self.fail(call, Some(req), ErrorCode::TooLarge).await,
            Err(code) => self.fail(call, Some(req), code).await,
        }
    }

    async fn message(&self, call: &mut Call<'_>, body: Body) {
        let connection = match self.connections.get(call.id).await {
            Ok(Some(connection)) => connection,
            // A message on a connection the relay holds no record of: its
            // `$connect` was missed or its record expired.
            Ok(None) => return self.refuse(call, None, ErrorCode::Unauthenticated).await,
            Err(_) => return self.fail(call, None, ErrorCode::Unavailable).await,
        };
        if let Stage::Member(member) = connection.stage {
            call.line.member = Some(member);
        }
        let request = match body {
            Body::Message(bytes) => wire::decode(&bytes),
            Body::Unreadable(_) | Body::None => Err(wire::Malformed { req: None }),
        };
        let request = match request {
            Ok(request) => request,
            Err(malformed) => {
                return match connection.stage {
                    Stage::Member(_) => self.fail(call, malformed.req, ErrorCode::Malformed).await,
                    _ => {
                        self.refuse(call, malformed.req, ErrorCode::Unauthenticated)
                            .await
                    }
                };
            }
        };
        call.line.kind = Some(kind(&request));
        match (connection.stage, request) {
            (Stage::Hello, Request::Hello { versions }) => {
                self.hello(call, connection, &versions).await
            }
            (Stage::Auth { nonce }, Request::Auth { key, signature }) => {
                match auth::verify(&self.relay_id, &nonce, &key, &signature) {
                    Ok(member) => self.welcome(call, connection, member).await,
                    Err(code) => self.refuse(call, None, code).await,
                }
            }
            (Stage::Member(member), request) => self.request(call, member, request).await,
            (_, request) => {
                self.refuse(call, request.req(), ErrorCode::Unauthenticated)
                    .await
            }
        }
    }

    /// Answers `hello` with a challenge, or refuses a member that speaks
    /// none of this relay's versions.
    async fn hello(&self, call: &mut Call<'_>, connection: Connection, versions: &[u64]) {
        let Some(version) = VERSIONS.into_iter().rev().find(|v| versions.contains(v)) else {
            return self.refuse(call, None, ErrorCode::UnsupportedVersion).await;
        };
        let mut nonce = [0u8; 32];
        if getrandom::fill(&mut nonce).is_err() {
            return self.refuse(call, None, ErrorCode::Unavailable).await;
        }
        let stage = Stage::Auth { nonce };
        if self
            .connections
            .put(
                call.id,
                Connection {
                    stage,
                    ..connection
                },
            )
            .await
            .is_err()
        {
            return self.refuse(call, None, ErrorCode::Unavailable).await;
        }
        let limits = [MAX_MESSAGE, MAX_PUSH, self.relay.config().max_frame];
        self.send(
            call,
            wire::challenge(version, &self.relay_id, &nonce, limits),
        )
        .await;
    }

    /// The connection acts as `member` from now on. It is stored as the
    /// member's before the member's spaces are read, so a push that adds
    /// the member is in the read or finds the connection to send `added`
    /// (RFC 0007, "Subscribe"). That `added` can reach the member before
    /// `welcome`, when the push posts it between the store and the post of
    /// `welcome`; the SDK then connects again and gets the space in the
    /// next `welcome`.
    async fn welcome(&self, call: &mut Call<'_>, connection: Connection, member: MemberId) {
        call.line.member = Some(member);
        let stage = Stage::Member(member);
        if self
            .connections
            .put(
                call.id,
                Connection {
                    stage,
                    ..connection
                },
            )
            .await
            .is_err()
        {
            return self.refuse(call, None, ErrorCode::Unavailable).await;
        }
        let store = self.relay.store();
        let (Ok(epoch), Ok(spaces)) = (store.epoch().await, store.members_of(member).await) else {
            return self.refuse(call, None, ErrorCode::Unavailable).await;
        };
        let spaces: Vec<[u8; 16]> = spaces.iter().map(|s| s.0).collect();
        self.send(call, wire::welcome(&member.0, &epoch.0, &spaces))
            .await;
    }

    /// A request of an authenticated member.
    async fn request(&self, call: &mut Call<'_>, member: MemberId, request: Request) {
        let relay = &self.relay;
        match request {
            Request::Push { req, space, frames } => {
                self.push(call, member, req, space, frames).await
            }
            Request::Pull(cursor) => {
                let Cursor {
                    req,
                    space,
                    epoch,
                    after,
                    limit,
                } = cursor;
                let url = self.downloads();
                let limit = limit.min(PAGE);
                match page::read(relay, &url, member, Some(req), space, epoch, after, limit).await {
                    Ok(page) => self.send(call, page.bytes).await,
                    Err(code) => self.refuse_read(call, member, Some(req), space, code).await,
                }
            }
            Request::Subscribe(cursor) => self.subscribe(call, member, cursor).await,
            Request::Unsubscribe { space, .. } => {
                if self.connections.unsubscribe(call.id, space).await.is_err() {
                    call.line.codes.push(ErrorCode::Unavailable);
                }
            }
            Request::Upload { req, space, size } => {
                let answer = match relay.begin_upload(member, space, size).await {
                    Ok((id, token)) => self
                        .urls
                        .upload(id, token, size)
                        .await
                        .map(|url| wire::upload(req, &id.0, &url)),
                    Err(code) => Err(code),
                };
                self.answer(call, req, answer).await
            }
            Request::Keys {
                req,
                space,
                epoch,
                after,
            } => {
                let url = self.downloads();
                let keys = relay
                    .keys(&url, member, space, epoch, after, KEYS_SPAN)
                    .await;
                let answer = keys.map(|keys| wire::keys(req, space, &keys));
                self.answer(call, req, answer).await
            }
            Request::PersonKeys { req, space, after } => {
                let page = relay.person_keys_page(member, space, after).await;
                let answer =
                    page.map(|page| wire::person_keys(req, space, &page.records, page.next));
                self.answer(call, req, answer).await
            }
            Request::PutPersonKeys {
                req,
                space,
                records,
            } => {
                let put = relay.put_person_keys(member, space, records).await;
                self.answer(call, req, put.map(|()| wire::ok(req))).await
            }
            Request::Admit { req, admission } => {
                let admitted = relay.admit(&self.relay_id, &admission).await;
                self.answer(call, req, admitted.map(|()| wire::ok(req)))
                    .await
            }
            Request::Ping { req } => {
                self.send(call, wire::pong(req)).await;
                self.sweep_followed(call).await;
            }
            Request::Pairing(pairing) => self.pairing(call, member, pairing).await,
            Request::File(file) => {
                let req = file.req();
                let answer = self.file(member, file).await;
                self.answer(call, req, answer).await
            }
            Request::Hello { .. } | Request::Auth { .. } => {
                self.fail(call, None, ErrorCode::Malformed).await
            }
        }
    }

    /// Checks and appends the frames, answers `pushed`, tells the members
    /// the push made current with `added`, and delivers what it appended
    /// to the space's subscribers. Delivery is best-effort (RFC 0007,
    /// "Delivery to subscribers").
    async fn push(
        &self,
        call: &mut Call<'_>,
        member: MemberId,
        req: u64,
        space: SpaceId,
        frames: Vec<Frame>,
    ) {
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
        let checked = self.relay.push_frames(member, space, frames).await;
        call.line
            .codes
            .extend(checked.results.iter().filter_map(|result| match result {
                Pushed::Rejected(code) => Some(*code),
                _ => None,
            }));
        self.send(call, wire::pushed(req, &checked.results)).await;
        for added in &checked.added {
            let Ok(connections) = self.connections.of_member(*added).await else {
                continue;
            };
            for id in connections {
                self.post_to(call, &id, wire::added(space)).await;
            }
        }
        let accepted = checked.results.iter().filter_map(|result| match result {
            Pushed::Accepted(position) => Some(*position),
            _ => None,
        });
        let (first, last) = accepted.fold((u64::MAX, 0), |(lo, hi), p| (lo.min(p), hi.max(p)));
        if last > 0 {
            self.deliver(call, space, first - 1, last).await;
        }
    }

    /// Posts the entries of `space` after `after`, up to `last`, to each of
    /// its subscribers, read as each subscriber's member, so a member that
    /// is no longer current reads nothing but its removal: its subscription
    /// ends with `removed_member`, which carries the control change that
    /// removed it, as in the WebSocket server.
    async fn deliver(&self, call: &mut Call<'_>, space: SpaceId, after: u64, last: u64) {
        let Ok(subscribers) = self.connections.subscribers(space).await else {
            return;
        };
        let url = self.downloads();
        for (id, subscription) in subscribers {
            let mut cursor = after;
            while cursor < last {
                let read = page::read(
                    &self.relay,
                    &url,
                    subscription.member,
                    None,
                    space,
                    subscription.epoch,
                    cursor,
                    (last - cursor).min(PAGE),
                )
                .await;
                match read {
                    Ok(page) => {
                        let Some(end) = page.last else { break };
                        if !self.post_to(call, &id, page.bytes).await {
                            break;
                        }
                        cursor = end;
                    }
                    Err(code) => {
                        let code = match code {
                            ErrorCode::NotMember => ErrorCode::RemovedMember,
                            code => code,
                        };
                        call.line.codes.push(code);
                        let refused = page::refusal(
                            &self.relay,
                            subscription.member,
                            Some(subscription.req),
                            space,
                            code,
                        )
                        .await;
                        self.post_to(call, &id, refused).await;
                        let _ = self.connections.unsubscribe(&id, space).await;
                        break;
                    }
                }
            }
        }
    }

    /// Subscribes the connection, then posts the catch-up pages with the
    /// request id until the head, as the WebSocket server does; what a push
    /// appends meanwhile reaches it through [`Self::deliver`] too, and the
    /// member skips a position it already holds.
    async fn subscribe(&self, call: &mut Call<'_>, member: MemberId, cursor: Cursor) {
        let Cursor {
            req,
            space,
            epoch,
            mut after,
            ..
        } = cursor;
        let subscription = Subscription { member, req, epoch };
        if self
            .connections
            .subscribe(call.id, space, subscription)
            .await
            .is_err()
        {
            return self.fail(call, Some(req), ErrorCode::Unavailable).await;
        }
        let url = self.downloads();
        loop {
            let read = page::read(
                &self.relay,
                &url,
                member,
                Some(req),
                space,
                epoch,
                after,
                PAGE,
            );
            match read.await {
                Ok(page) => {
                    let end = page.last;
                    let head = page.head;
                    self.send(call, page.bytes).await;
                    match end {
                        Some(end) if end < head => after = end,
                        _ => return,
                    }
                }
                Err(code) => {
                    let _ = self.connections.unsubscribe(call.id, space).await;
                    return self.refuse_read(call, member, Some(req), space, code).await;
                }
            }
        }
    }
}

mod file;
mod pairing;

/// The type of a request, as its message names it.
pub fn kind(request: &Request) -> &'static str {
    match request {
        Request::Hello { .. } => "hello",
        Request::Auth { .. } => "auth",
        Request::Push { .. } => "push",
        Request::Pull(_) => "pull",
        Request::Subscribe(_) => "subscribe",
        Request::Unsubscribe { .. } => "unsubscribe",
        Request::Upload { .. } => "upload",
        Request::Keys { .. } => "keys",
        Request::PersonKeys { .. } => "person-keys",
        Request::PutPersonKeys { .. } => "put-person-keys",
        Request::Admit { .. } => "admit",
        Request::Ping { .. } => "ping",
        Request::Pairing(pairing) => pairing.kind(),
        Request::File(file) => file.kind(),
    }
}
