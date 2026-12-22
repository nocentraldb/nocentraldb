//! The session's messages to and from the relay, each within the answer
//! bound (RFC 0007, "Liveness").

use std::time::Duration;

use super::super::time::{self, Instant};
use super::super::transport::Transport;
use super::super::wire::{self, Answer};
use super::sending::{self, sending};
use super::{ANSWER, End, Session, lost};
use crate::db::lock;

impl<T: Transport> Session<'_, T> {
    pub(super) fn req(&mut self) -> u64 {
        self.next_req += 1;
        self.next_req
    }

    /// Sends `message`, unless the app paused syncing meanwhile, and sets
    /// its answer due [`ANSWER`] from now. A send that does not complete by
    /// then, as on a connection whose packets are dropped once its send
    /// buffer is full, is a lost connection.
    pub(super) async fn send(&mut self, message: Vec<u8>) -> Result<(), End> {
        let inner = self.db.upgrade().ok_or(End::Dropped)?;
        sending(&mut lock(&inner), &message)?;
        drop(inner);
        self.due = Instant::now() + ANSWER;
        match time::timeout(ANSWER, self.ws.send(message)).await {
            Ok(Ok(())) => Ok(()),
            _ => Err(lost()),
        }
    }

    /// What is left of the bound of the last message sent.
    fn left(&self) -> Duration {
        self.due.saturating_duration_since(Instant::now())
    }

    /// The answer to the request `req`; what arrives before it is handled
    /// as a message the relay sent on its own. A relay that does not
    /// answer within [`ANSWER`] of the request's send is a lost connection.
    pub(super) async fn ask(&mut self, req: u64) -> Result<Answer, End> {
        let left = self.left();
        let answer = async {
            loop {
                let answer = self.recv().await?;
                if answer.req() == Some(req) {
                    return Ok(answer);
                }
                self.live(answer)?;
            }
        };
        time::timeout(left, answer)
            .await
            .unwrap_or_else(|_| Err(lost()))
    }

    /// The next message, within [`ANSWER`] of the last send.
    pub(super) async fn answer_in_time(&mut self) -> Result<Answer, End> {
        let left = self.left();
        time::timeout(left, self.recv())
            .await
            .unwrap_or_else(|_| Err(lost()))
    }

    /// The next message from the relay.
    pub(super) async fn recv(&mut self) -> Result<Answer, End> {
        match self.ws.recv().await {
            Some(bytes) => {
                sending::received(self.db, &bytes);
                wire::decode(&bytes).map_err(|_| lost())
            }
            None => Err(lost()),
        }
    }
}
