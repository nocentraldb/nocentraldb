//! A member's requests of an account's pairing mailbox (RFC 0019, "In the
//! protocol"), as the WebSocket server answers them
//! (`ncdb-relay-server`, `connection/pairing.rs`). Every check runs in the
//! relay core. Which mailbox a connection follows lives in [`Connections`]
//! between invocations, and requests, answers and closes reach the
//! connections they are for through the connection API.
//!
//! No timer runs between invocations, so the relay deletes what lapsed in a
//! mailbox when it next reads that mailbox (RFC 0019, "In the backend"):
//! before a device follows it, before a request or a wait is posted to it,
//! and after a `ping` from a connection that follows it. A follower's idle
//! connection pings every 5 minutes (RFC 0007, "Liveness"), so it learns
//! within that time, with no other call, that a request closed with the
//! reason `"lapsed"`. Each sweep reads its own mailbox only, never the
//! whole table. Until then, the relay core reads a lapsed request as gone,
//! and a device knows from its until when it lapses.

use ncdb_core::ids::MemberId;
use ncdb_relay::ErrorCode;
use ncdb_relay::pairing::{PairingError, Posted, Status};
use ncdb_relay::store::file::FileStore;
use ncdb_relay::store::pairing::PairingStore;
use ncdb_relay::wire::{self, Closed, PairingRequest};

use super::{Call, FileUrls, Handler, Urls};
use crate::connections::{ConnectionApi, Connections};

impl<S, C, A, U> Handler<S, C, A, U>
where
    S: PairingStore + FileStore,
    C: Connections,
    A: ConnectionApi,
    U: Urls<S> + FileUrls<S>,
{
    /// A pairing request of `member` on the event's connection. The
    /// connection stays open whatever the answer.
    pub(super) async fn pairing(
        &self,
        call: &mut Call<'_>,
        member: MemberId,
        request: PairingRequest,
    ) {
        let relay = &self.relay;
        let req = request.req();
        match request {
            PairingRequest::Mailbox { identity, .. } => {
                let record = relay.mailbox(identity).await;
                let answer = record.map(|record| wire::mailbox(req, &identity, &record));
                self.answer(call, req, answer).await
            }
            PairingRequest::FollowMailbox {
                certificate,
                record,
                ..
            } => match relay.follow_mailbox(member, &certificate, &record).await {
                Ok(identity) => self.follow(call, identity, member, req).await,
                Err(code) => self.fail(call, Some(req), code).await,
            },
            PairingRequest::UnfollowMailbox { .. } => {
                match self.connections.unfollow(call.id).await {
                    Ok(()) => self.send(call, wire::ok(req)).await,
                    Err(_) => self.fail(call, Some(req), ErrorCode::Unavailable).await,
                }
            }
            PairingRequest::RequestPairing {
                identity, sealed, ..
            } => {
                self.sweep(call, identity).await;
                let live = sealed.clone();
                let posted = relay.request_pairing(member, identity, sealed).await;
                if let Some(posted) = self.posted(call, req, posted).await {
                    if let Some(replaced) = posted.replaced.filter(|r| !r.wait) {
                        let closed = wire::pairing_closed(replaced.id, Closed::Replaced);
                        self.to_followers(call, replaced.identity, closed).await;
                    }
                    let message = wire::pairing_request(
                        posted.id,
                        member,
                        posted.posted_at,
                        posted.until,
                        &live,
                    );
                    self.to_followers(call, identity, message).await;
                }
            }
            PairingRequest::WaitPairing { identity, .. } => {
                self.sweep(call, identity).await;
                let posted = relay.wait_pairing(member, identity).await;
                let replaced = self
                    .posted(call, req, posted)
                    .await
                    .and_then(|p| p.replaced);
                if let Some(replaced) = replaced.filter(|r| !r.wait) {
                    let closed = wire::pairing_closed(replaced.id, Closed::Replaced);
                    self.to_followers(call, replaced.identity, closed).await;
                }
            }
            PairingRequest::AnswerPairing { id, sealed, .. } => {
                let Some(following) = self.following(call, req).await else {
                    return;
                };
                let live = sealed.clone();
                let poster = match relay.answer_pairing(following, member, id, sealed).await {
                    Ok(poster) => poster,
                    Err(code) => return self.fail(call, Some(req), code).await,
                };
                self.send(call, wire::ok(req)).await;
                let answer = wire::pairing_answer(None, id, live.as_deref());
                self.to_member(call, poster, answer).await;
                let reason = match live {
                    Some(_) => Closed::Answered,
                    None => Closed::Declined,
                };
                if let Some(identity) = following {
                    let closed = wire::pairing_closed(id, reason);
                    self.to_followers(call, identity, closed).await;
                }
            }
            PairingRequest::SendPairing {
                member: waiting,
                sealed,
                ..
            } => {
                let Some(following) = self.following(call, req).await else {
                    return;
                };
                let live = sealed.clone();
                match relay.send_pairing(following, waiting, sealed).await {
                    Ok(wait) => {
                        self.send(call, wire::ok(req)).await;
                        let answer = wire::pairing_answer(None, wait, Some(&live));
                        self.to_member(call, waiting, answer).await;
                    }
                    Err(code) => self.fail(call, Some(req), code).await,
                }
            }
            PairingRequest::ChallengePairing { id, positions, .. } => {
                let Some(following) = self.following(call, req).await else {
                    return;
                };
                let challenged = relay
                    .challenge_pairing(following, member, id, positions)
                    .await;
                let poster = match challenged {
                    Ok(poster) => poster,
                    Err(code) => return self.fail(call, Some(req), code).await,
                };
                self.send(call, wire::ok(req)).await;
                let challenge = wire::pairing_challenge(id, positions);
                self.to_member(call, poster, challenge).await;
                if let Some(identity) = following {
                    let closed = wire::pairing_closed(id, Closed::Challenged);
                    self.to_followers_except(call, identity, member, closed)
                        .await;
                }
            }
            PairingRequest::PairingStatus { id, .. } => {
                let status = relay.pairing_status(member, id).await;
                let answer = status.map(|status| match status {
                    Status::Open { until, positions } => {
                        wire::pairing_posted(req, id, until, positions)
                    }
                    Status::Answered(sealed) => {
                        wire::pairing_answer(Some(req), id, sealed.as_deref())
                    }
                });
                self.answer(call, req, answer).await
            }
            PairingRequest::WithdrawPairing { id, .. } => {
                match relay.withdraw_pairing(member, id).await {
                    Ok(pairing) => {
                        self.send(call, wire::ok(req)).await;
                        if !pairing.wait {
                            let closed = wire::pairing_closed(id, Closed::Withdrawn);
                            self.to_followers(call, pairing.identity, closed).await;
                        }
                    }
                    Err(code) => self.fail(call, Some(req), code).await,
                }
            }
        }
    }

    /// The mailbox the event's connection follows, `Some(None)` when it
    /// follows none; `None` once it answered that the store failed.
    async fn following(&self, call: &mut Call<'_>, req: u64) -> Option<Option<[u8; 32]>> {
        match self.connections.following(call.id).await {
            Ok(following) => Some(following),
            Err(_) => {
                self.fail(call, Some(req), ErrorCode::Unavailable).await;
                None
            }
        }
    }

    /// Answers a request or a wait with `pairing-posted`, or its refusal
    /// with the retry after of a full mailbox; what was posted, if anything.
    async fn posted(
        &self,
        call: &mut Call<'_>,
        req: u64,
        posted: Result<Posted, PairingError>,
    ) -> Option<Posted> {
        match posted {
            Ok(posted) => {
                let answer = wire::pairing_posted(req, posted.id, posted.until, None);
                self.send(call, answer).await;
                Some(posted)
            }
            Err(error) => {
                call.line.codes.push(error.code);
                let refused = wire::error_after(Some(req), error.code, error.retry_after);
                self.send(call, refused).await;
                None
            }
        }
    }

    /// The event's connection, of `member`, follows the mailbox of
    /// `identity` from now on, in place of any it followed: it answers
    /// `ok`, then each open request, a challenged one only when `member`
    /// challenged it. It is listed among the followers before it reads
    /// them, so that it misses no request posted in between; such a request
    /// may come twice.
    async fn follow(&self, call: &mut Call<'_>, identity: [u8; 32], member: MemberId, req: u64) {
        if self.connections.follow(call.id, identity).await.is_err() {
            return self.fail(call, Some(req), ErrorCode::Unavailable).await;
        }
        self.send(call, wire::ok(req)).await;
        self.sweep(call, identity).await;
        let open = self.relay.open_requests(Some(identity)).await;
        for pairing in open.unwrap_or_default() {
            let Some(sealed) = pairing.sealed.as_deref() else {
                continue;
            };
            if pairing.challenge.is_some_and(|c| c.member != member) {
                continue;
            }
            let message = wire::pairing_request(
                pairing.id,
                pairing.member,
                pairing.posted_at,
                pairing.until,
                sealed,
            );
            self.send(call, message).await;
        }
    }

    /// After a `ping`: sweeps the mailbox the event's connection follows,
    /// if any, so that its follower learns within one idle interval of
    /// RFC 0007's "Liveness" that a request lapsed.
    pub(super) async fn sweep_followed(&self, call: &mut Call<'_>) {
        if let Ok(Some(identity)) = self.connections.following(call.id).await {
            self.sweep(call, identity).await;
        }
    }

    /// Deletes what lapsed in the mailbox of `identity`, and tells its
    /// followers of each request that lapsed open. A sweep the backend
    /// fails is tried again at the next read: the relay core reads a lapsed
    /// request as gone already.
    async fn sweep(&self, call: &mut Call<'_>, identity: [u8; 32]) {
        let Ok(lapsed) = self.relay.sweep_mailbox(identity).await else {
            return;
        };
        for lapsed in lapsed.into_iter().filter(|l| l.open && !l.wait) {
            let closed = wire::pairing_closed(lapsed.id, Closed::Lapsed);
            self.to_followers(call, lapsed.identity, closed).await;
        }
    }

    /// Posts `message` to each connection that follows the mailbox of
    /// `identity`. Delivery is best-effort.
    async fn to_followers(&self, call: &mut Call<'_>, identity: [u8; 32], message: Vec<u8>) {
        let Ok(followers) = self.connections.followers(identity).await else {
            return;
        };
        for id in followers {
            self.post_to(call, &id, message.clone()).await;
        }
    }

    /// Posts `message` to each connection that follows the mailbox of
    /// `identity` and is not a connection of `member`. Delivery is
    /// best-effort.
    async fn to_followers_except(
        &self,
        call: &mut Call<'_>,
        identity: [u8; 32],
        member: MemberId,
        message: Vec<u8>,
    ) {
        let Ok(followers) = self.connections.followers(identity).await else {
            return;
        };
        let own = self.connections.of_member(member).await.unwrap_or_default();
        for id in followers.iter().filter(|id| !own.contains(id)) {
            self.post_to(call, id, message.clone()).await;
        }
    }

    /// Posts `message` to each open connection of `member`. Delivery is
    /// best-effort.
    async fn to_member(&self, call: &mut Call<'_>, member: MemberId, message: Vec<u8>) {
        let Ok(connections) = self.connections.of_member(member).await else {
            return;
        };
        for id in connections {
            self.post_to(call, &id, message.clone()).await;
        }
    }
}
