//! The pairing mailbox in a session (RFC 0019, "In the protocol"): the
//! session sends the messages the app's calls queued and hands each answer
//! back by its request id, follows the mailbox while the app follows the
//! requests and the device holds the account key, and stops following
//! when the app stops. After a reconnect it follows again, so the relay
//! sends every open request again, and it asks after this database's own
//! open request with `pairing-status`, since an answer sent while it was
//! offline is lost (RFC 0019: delivery is best-effort).

use tokio::sync::oneshot;

use super::super::transport::Transport;
use super::super::wire::{self, Answer};
use super::{End, Session, with};
use crate::mailbox::{self, Message};

/// Where the relay's answer to a pairing message goes.
pub(super) enum Reply {
    /// To the app's call that queued it.
    App(oneshot::Sender<Answer>),
    /// To this database's own request, which a new session asked after.
    Status([u8; 16]),
    /// To the session itself: whether the relay let the device follow.
    Follow,
}

/// What a session keeps of the mailbox.
#[derive(Default)]
pub(super) struct Mailbox {
    /// The pairing messages sent, by request id, until their answer.
    pub(super) replies: std::collections::BTreeMap<u64, Reply>,
    /// Whether the session sent `follow-mailbox` and not `unfollow-mailbox`
    /// since.
    following: bool,
    /// Whether the relay confirmed the follow: a message that only a
    /// follower may send waits for it.
    followed: bool,
    /// The code the relay refused to let the device follow with in this
    /// session: it does not ask again until it reconnects, and a message
    /// that only a follower may send gets this refusal.
    refused: Option<String>,
    /// Whether the session asked after this database's own request.
    asked: bool,
}

impl<T: Transport> Session<'_, T> {
    /// Sends the queued pairing messages, asks after this database's own
    /// request once per session, and follows or stops following the
    /// mailbox as the app's followers ask.
    pub(super) async fn mailbox(&mut self) -> Result<(), End> {
        if !self.mailbox.asked {
            self.mailbox.asked = true;
            if let Some(id) = with(self.db, |inner| mailbox::outgoing(inner))? {
                let req = self.req();
                self.send(Message::Status { id }.encode(req)).await?;
                self.mailbox.replies.insert(req, Reply::Status(id));
            }
        }
        let queued = with(self.db, |inner| {
            inner
                .sync
                .as_mut()
                .map(|sync| std::mem::take(&mut sync.mailbox.queue))
                .unwrap_or_default()
        })?;
        let mut held = std::collections::VecDeque::new();
        for command in queued {
            if command.message.needs_follow() && !self.mailbox.followed {
                match &self.mailbox.refused {
                    Some(code) => {
                        let _ = command.reply.send(Answer::Error {
                            req: None,
                            code: code.clone(),
                            retry_after: None,
                            removal: None,
                        });
                    }
                    None => held.push_back(command),
                }
                continue;
            }
            let req = self.req();
            self.mailbox.replies.insert(req, Reply::App(command.reply));
            self.send(command.message.encode(req)).await?;
        }
        if !held.is_empty() {
            // Sent once the relay confirmed the follow, ahead of what the
            // app queued since.
            with(self.db, |inner| {
                if let Some(sync) = inner.sync.as_mut() {
                    held.append(&mut sync.mailbox.queue);
                    sync.mailbox.queue = held;
                }
            })?;
        }
        let wants = with(self.db, |inner| mailbox::wants_to_follow(inner))?;
        if wants && !self.mailbox.following && self.mailbox.refused.is_none() {
            let Some((certificate, record)) = with(self.db, |inner| mailbox::follow(inner))? else {
                return Ok(());
            };
            with(self.db, mailbox::forget_incoming)?;
            let req = self.req();
            self.mailbox.following = true;
            self.mailbox.replies.insert(req, Reply::Follow);
            self.send(wire::pairing::follow_mailbox(req, &certificate, &record))
                .await?;
        } else if !wants && self.mailbox.following {
            let req = self.req();
            self.mailbox.following = false;
            self.mailbox.followed = false;
            // The `ok` needs no one; requests that arrive before it are
            // forgotten with the rest.
            let (reply, _) = oneshot::channel();
            self.mailbox.replies.insert(req, Reply::App(reply));
            self.send(wire::pairing::unfollow_mailbox(req)).await?;
            with(self.db, mailbox::forget_incoming)?;
        }
        Ok(())
    }

    /// Handles a pairing message: the answer to one the session sent, by
    /// its request id, or one the relay sent on its own. Gives the message
    /// back when it is neither.
    pub(super) fn mailbox_answer(&mut self, answer: Answer) -> Result<Option<Answer>, End> {
        if let Some(req) = answer.req()
            && let Some(reply) = self.mailbox.replies.remove(&req)
        {
            match reply {
                Reply::App(sender) => {
                    let _ = sender.send(answer);
                }
                Reply::Status(id) => with(self.db, |inner| mailbox::settle(inner, id, &answer))?,
                Reply::Follow => match answer {
                    Answer::Error { code, .. } => {
                        self.mailbox.following = false;
                        with(self.db, |inner| {
                            mailbox::forget_incoming(inner);
                            if let Some(sync) = inner.sync.as_mut() {
                                sync.error = Some(wire::mapped_code(&code));
                                sync.mailbox.wake.notify_one();
                            }
                        })?;
                        self.mailbox.refused = Some(code);
                    }
                    _ => {
                        // A follow the app stopped before the relay
                        // confirmed it stays unconfirmed.
                        self.mailbox.followed = self.mailbox.following;
                        with(self.db, |inner| {
                            if let Some(sync) = inner.sync.as_ref() {
                                sync.mailbox.wake.notify_one();
                            }
                        })?;
                    }
                },
            }
            return Ok(None);
        }
        match answer {
            Answer::PairingRequest { .. }
            | Answer::PairingChallenge { .. }
            | Answer::PairingClosed { .. }
            | Answer::PairingReply { .. } => {
                with(self.db, |inner| mailbox::live(inner, answer))?;
                Ok(None)
            }
            answer => Ok(Some(answer)),
        }
    }
}
