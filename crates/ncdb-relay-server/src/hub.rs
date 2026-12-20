//! Where a push tells the subscriptions of its space that the log grew
//! (RFC 0007, "Subscribe": nothing polls), and the open connections of a
//! member that it was added to a space (RFC 0007, "Subscribe"). Each space has a
//! watch of its head; a subscription waits for it to change and then reads
//! its new entries through the relay core. Each authenticated connection
//! is listed under its member, with its outgoing queue, and under the
//! account whose pairing mailbox it follows (RFC 0019, "Who reads and who
//! posts"), so that a request, an answer or a close reaches the
//! connections it is for.
//!
//! **What this does not do.** It only sees the pushes of this server
//! process: another process that appends to the same SQLite database does
//! not wake this one's subscriptions, nor tell this one's connections that
//! their member was added.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_relay::store::Position;
use tokio::sync::{mpsc, watch};

use crate::connection::Out;
use crate::wire;

/// The outgoing queues of connections, by their id in the hub.
type Queues = HashMap<u64, mpsc::Sender<Out>>;

/// The heads the subscriptions of each space watch, and the open
/// connections of each member.
#[derive(Default)]
pub(crate) struct Hub {
    heads: Mutex<HashMap<SpaceId, watch::Sender<Position>>>,
    members: Mutex<HashMap<MemberId, Queues>>,
    followers: Mutex<HashMap<[u8; 32], Queues>>,
    next: AtomicU64,
}

/// Queues `message` on each of `queues` on a task of its own: best-effort,
/// so a slow connection holds up nobody, and one that closes first loses
/// it.
fn deliver<'a>(queues: impl Iterator<Item = &'a mpsc::Sender<Out>>, message: &[u8]) {
    for out in queues {
        let (out, message) = (out.clone(), message.to_vec());
        tokio::spawn(async move {
            let _ = out.send(Out::Message(message)).await;
        });
    }
}

impl Hub {
    /// Lists a connection of `member`, whose outgoing queue is `out`; its
    /// id in the hub.
    pub fn list(&self, member: MemberId, out: mpsc::Sender<Out>) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut members = self.members.lock().unwrap_or_else(|e| e.into_inner());
        members.entry(member).or_default().insert(id, out);
        id
    }

    /// The connection `id` of `member` closed.
    pub fn unlist(&self, member: MemberId, id: u64) {
        let mut members = self.members.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(connections) = members.get_mut(&member) {
            connections.remove(&id);
            if connections.is_empty() {
                members.remove(&member);
            }
        }
    }

    /// Sends `added {space}` to every open connection of each of `added`
    /// except `from`, which queues its own right after its `pushed`.
    /// Best-effort: each message waits for room in its connection's queue
    /// on a task of its own, so a slow connection does not hold up the
    /// push, and a connection that closes first loses it.
    pub fn added(&self, space: SpaceId, added: &[MemberId], from: u64) {
        let members = self.members.lock().unwrap_or_else(|e| e.into_inner());
        for member in added {
            let Some(connections) = members.get(member) else {
                continue;
            };
            for (_, out) in connections.iter().filter(|(id, _)| **id != from) {
                let out = out.clone();
                let message = wire::added(space);
                tokio::spawn(async move {
                    let _ = out.send(Out::Message(message)).await;
                });
            }
        }
    }

    /// The connection `id`, whose outgoing queue is `out`, follows the
    /// mailbox of the account `identity`.
    pub fn follow(&self, identity: [u8; 32], id: u64, out: mpsc::Sender<Out>) {
        let mut followers = self.followers.lock().unwrap_or_else(|e| e.into_inner());
        followers.entry(identity).or_default().insert(id, out);
    }

    /// The connection `id` no longer follows the mailbox of `identity`.
    pub fn unfollow(&self, identity: [u8; 32], id: u64) {
        let mut followers = self.followers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(connections) = followers.get_mut(&identity) {
            connections.remove(&id);
            if connections.is_empty() {
                followers.remove(&identity);
            }
        }
    }

    /// Sends `message` to every connection that follows the mailbox of
    /// `identity`. Best-effort, as `added` is.
    pub fn to_followers(&self, identity: [u8; 32], message: &[u8]) {
        let followers = self.followers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(connections) = followers.get(&identity) {
            deliver(connections.values(), message);
        }
    }

    /// Sends `message` to every connection that follows the mailbox of
    /// `identity` and is not a connection of `member`. Best-effort, as
    /// `added` is.
    pub fn to_followers_except(&self, identity: [u8; 32], member: MemberId, message: &[u8]) {
        let members = self.members.lock().unwrap_or_else(|e| e.into_inner());
        let followers = self.followers.lock().unwrap_or_else(|e| e.into_inner());
        let own = members.get(&member);
        if let Some(connections) = followers.get(&identity) {
            let others = connections
                .iter()
                .filter(|(id, _)| !own.is_some_and(|own| own.contains_key(id)))
                .map(|(_, out)| out);
            deliver(others, message);
        }
    }

    /// Sends `message` to every open connection of `member`. Best-effort,
    /// as `added` is.
    pub fn to_member(&self, member: MemberId, message: &[u8]) {
        let members = self.members.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(connections) = members.get(&member) {
            deliver(connections.values(), message);
        }
    }

    /// A watch that changes whenever an append to `space` is announced.
    pub fn watch(&self, space: SpaceId) -> watch::Receiver<Position> {
        let mut spaces = self.heads.lock().unwrap_or_else(|e| e.into_inner());
        spaces
            .entry(space)
            .or_insert_with(|| watch::channel(0).0)
            .subscribe()
    }

    /// Entries up to `head` were appended to `space`.
    pub fn appended(&self, space: SpaceId, head: Position) {
        let mut spaces = self.heads.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sender) = spaces.get(&space) {
            if sender.receiver_count() == 0 {
                spaces.remove(&space);
            } else {
                sender.send_modify(|h| *h = (*h).max(head));
            }
        }
    }
}
