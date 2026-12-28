//! One connection's requests of an account's pairing mailbox (RFC 0019,
//! "In the protocol"). Every check runs in the relay core; this module
//! keeps which mailbox the connection follows, answers, and hands requests,
//! answers and closes to the connections they are for through the hub.

use ncdb_core::ids::MemberId;
use ncdb_relay::pairing::{PairingError, Status};
use ncdb_relay::store::TokenUrls;
use ncdb_relay::store::file::FileTokenUrls;
use ncdb_relay::store::pairing::{Pairing, PairingStore};
use ncdb_relay::wire::{self, Closed, PairingRequest};

use super::{Connection, blocking};

/// `pairing-request` of an open request, as a follower receives it.
fn request_message(pairing: &Pairing) -> Option<Vec<u8>> {
    let sealed = pairing.sealed.as_deref()?;
    Some(wire::pairing_request(
        pairing.id,
        pairing.member,
        pairing.posted_at,
        pairing.until,
        sealed,
    ))
}

impl<S: TokenUrls + PairingStore + FileTokenUrls + 'static> Connection<S> {
    /// A pairing request of `member`, on the connection listed in the hub
    /// as `id`. The connection stays open whatever the answer.
    pub(super) async fn pairing(&mut self, member: MemberId, id: u64, request: PairingRequest) {
        let relay = self.shared.relay.clone();
        let req = request.req();
        match request {
            PairingRequest::Mailbox { identity, .. } => {
                let record = blocking(async move { relay.mailbox(identity).await }).await;
                let answer = record.map(|record| wire::mailbox(req, &identity, &record));
                self.answer(req, answer).await;
            }
            PairingRequest::FollowMailbox {
                certificate,
                record,
                ..
            } => {
                let followed =
                    blocking(
                        async move { relay.follow_mailbox(member, &certificate, &record).await },
                    )
                    .await;
                match followed {
                    Ok(identity) => self.follow(identity, member, id, req).await,
                    Err(code) => {
                        self.fail(Some(req), code).await;
                    }
                }
            }
            PairingRequest::UnfollowMailbox { .. } => {
                self.unfollow(id);
                self.send(wire::ok(req)).await;
            }
            PairingRequest::RequestPairing {
                identity, sealed, ..
            } => {
                let live = sealed.clone();
                let posted =
                    blocking(async move { relay.request_pairing(member, identity, sealed).await })
                        .await;
                if let Some(posted) = self.posted(req, posted).await {
                    if let Some(replaced) = posted.replaced.filter(|r| !r.wait) {
                        let closed = wire::pairing_closed(replaced.id, Closed::Replaced);
                        self.shared.hub.to_followers(replaced.identity, &closed);
                    }
                    let message = wire::pairing_request(
                        posted.id,
                        member,
                        posted.posted_at,
                        posted.until,
                        &live,
                    );
                    self.shared.hub.to_followers(identity, &message);
                }
            }
            PairingRequest::WaitPairing { identity, .. } => {
                let posted =
                    blocking(async move { relay.wait_pairing(member, identity).await }).await;
                let replaced = self.posted(req, posted).await.and_then(|p| p.replaced);
                if let Some(replaced) = replaced.filter(|r| !r.wait) {
                    let closed = wire::pairing_closed(replaced.id, Closed::Replaced);
                    self.shared.hub.to_followers(replaced.identity, &closed);
                }
            }
            PairingRequest::AnswerPairing {
                id: request,
                sealed,
                ..
            } => {
                let following = self.following;
                let live = sealed.clone();
                let answered = blocking(async move {
                    relay
                        .answer_pairing(following, member, request, sealed)
                        .await
                })
                .await;
                let poster = match answered {
                    Ok(poster) => poster,
                    Err(code) => {
                        self.fail(Some(req), code).await;
                        return;
                    }
                };
                self.send(wire::ok(req)).await;
                let hub = &self.shared.hub;
                hub.to_member(
                    poster,
                    &wire::pairing_answer(None, request, live.as_deref()),
                );
                let reason = match live {
                    Some(_) => Closed::Answered,
                    None => Closed::Declined,
                };
                if let Some(identity) = following {
                    hub.to_followers(identity, &wire::pairing_closed(request, reason));
                }
            }
            PairingRequest::SendPairing {
                member: waiting,
                sealed,
                ..
            } => {
                let following = self.following;
                let live = sealed.clone();
                let sent =
                    blocking(async move { relay.send_pairing(following, waiting, sealed).await })
                        .await;
                match sent {
                    Ok(wait) => {
                        self.send(wire::ok(req)).await;
                        let answer = wire::pairing_answer(None, wait, Some(&live));
                        self.shared.hub.to_member(waiting, &answer);
                    }
                    Err(code) => {
                        self.fail(Some(req), code).await;
                    }
                }
            }
            PairingRequest::ChallengePairing {
                id: request,
                positions,
                ..
            } => {
                let following = self.following;
                let challenged = blocking(async move {
                    relay
                        .challenge_pairing(following, member, request, positions)
                        .await
                })
                .await;
                let poster = match challenged {
                    Ok(poster) => poster,
                    Err(code) => {
                        self.fail(Some(req), code).await;
                        return;
                    }
                };
                self.send(wire::ok(req)).await;
                let hub = &self.shared.hub;
                hub.to_member(poster, &wire::pairing_challenge(request, positions));
                if let Some(identity) = following {
                    let closed = wire::pairing_closed(request, Closed::Challenged);
                    hub.to_followers_except(identity, member, &closed);
                }
            }
            PairingRequest::PairingStatus { id: request, .. } => {
                let status =
                    blocking(async move { relay.pairing_status(member, request).await }).await;
                let answer = status.map(|status| match status {
                    Status::Open { until, positions } => {
                        wire::pairing_posted(req, request, until, positions)
                    }
                    Status::Answered(sealed) => {
                        wire::pairing_answer(Some(req), request, sealed.as_deref())
                    }
                });
                self.answer(req, answer).await;
            }
            PairingRequest::WithdrawPairing { id: request, .. } => {
                let withdrawn =
                    blocking(async move { relay.withdraw_pairing(member, request).await }).await;
                match withdrawn {
                    Ok(pairing) => {
                        self.send(wire::ok(req)).await;
                        if !pairing.wait {
                            let closed = wire::pairing_closed(request, Closed::Withdrawn);
                            self.shared.hub.to_followers(pairing.identity, &closed);
                        }
                    }
                    Err(code) => {
                        self.fail(Some(req), code).await;
                    }
                }
            }
        }
    }

    /// Answers a request or a wait with `pairing-posted`, or its refusal
    /// with the retry after of a full mailbox; what was posted, if anything.
    async fn posted(
        &self,
        req: u64,
        posted: Result<ncdb_relay::pairing::Posted, PairingError>,
    ) -> Option<ncdb_relay::pairing::Posted> {
        match posted {
            Ok(posted) => {
                self.send(wire::pairing_posted(req, posted.id, posted.until, None))
                    .await;
                Some(posted)
            }
            Err(error) => {
                self.send(wire::error_after(Some(req), error.code, error.retry_after))
                    .await;
                None
            }
        }
    }

    /// The connection of `member` follows the mailbox of `identity` from now
    /// on, in place of any it followed: it answers `ok`, then each open
    /// request, a challenged one only when `member` challenged it. It is
    /// listed among the followers before it reads them, so that it misses
    /// no request posted in between; such a request may come twice.
    async fn follow(&mut self, identity: [u8; 32], member: MemberId, id: u64, req: u64) {
        self.unfollow(id);
        self.shared.hub.follow(identity, id, self.out.clone());
        self.following = Some(identity);
        self.send(wire::ok(req)).await;
        let relay = self.shared.relay.clone();
        let open = blocking(async move { relay.open_requests(Some(identity)).await }).await;
        let open = open.unwrap_or_default().into_iter();
        for pairing in open.filter(|p| p.challenge.is_none_or(|c| c.member == member)) {
            if let Some(message) = request_message(&pairing) {
                self.send(message).await;
            }
        }
    }

    /// The connection follows no mailbox from now on.
    pub(super) fn unfollow(&mut self, id: u64) {
        if let Some(identity) = self.following.take() {
            self.shared.hub.unfollow(identity, id);
        }
    }
}
