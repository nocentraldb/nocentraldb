//! One connection to the relay (RFC 0007, "Opening a connection" and
//! "Island mode"): authenticate, then for every space pull from its
//! cursor to the head, push what the relay has not confirmed in local
//! order, and subscribe from the new cursor; then fold live entries as
//! they arrive and push each new write.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use ed25519_dalek::{Signer, SigningKey};
use ncdb_core::ids::SpaceId;
use tokio::sync::watch;

use super::time::{self, Instant};
use super::transport::{self, Transport};
use super::wire::{self, Answer};
use super::{Connection, again, apply, finalize, large, merge, pages};
use crate::db::{Inner, lock};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod added_during_ask;
pub(super) mod admission;
mod ended;
pub(in crate::sync) mod files;
mod io;
mod join;
mod loads;
mod mailbox;
mod person_keys;
mod sending;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod stalled_send;
mod upload;

use ended::{ended, lost};
use sending::running;
use upload::{Retries, Uploaded};

/// A member sends `ping` after this long without a message (RFC 0007,
/// "Liveness"). The tests shorten this and every bound below.
pub(super) const IDLE: Duration = if cfg!(test) {
    Duration::from_millis(300)
} else {
    Duration::from_secs(5 * 60)
};

/// The longest the WebSocket handshake may take. The tests' bound is
/// short enough for `tests/timeouts.rs` to see a hung relay lost, and long
/// enough that a relay answering late on a loaded machine is not: at 500
/// ms, the sync suites lost such a relay again and again under `pnpm
/// gates`, until their wait ran out (NOC-331).
pub(super) const CONNECT: Duration = if cfg!(test) {
    Duration::from_secs(5)
} else {
    Duration::from_secs(30)
};

/// The longest the relay may take to answer a request, `ping` included;
/// a relay that does not answer in time is a lost connection. The tests'
/// bound is [`CONNECT`]'s, for the same reason.
pub(super) const ANSWER: Duration = if cfg!(test) {
    Duration::from_secs(5)
} else {
    Duration::from_secs(30)
};

/// Waits until `deadline`, or forever without one.
async fn until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// How a session ended.
pub(super) enum End {
    /// The database was dropped: syncing ends.
    Dropped,
    /// The app paused syncing: the connection is dropped until it resumes.
    Paused,
    /// The connection was lost or the relay ended it; the member
    /// reconnects. `progress` says whether the session synced every space
    /// once, so that the backoff starts over; `retry_after` is how long the
    /// relay asked the member to wait (RFC 0007, `rate_limited`).
    Lost {
        progress: bool,
        retry_after: Option<Duration>,
    },
}

struct Session<'a, T: Transport> {
    ws: T,
    db: &'a Weak<Mutex<Inner>>,
    epoch: [u8; 16],
    next_req: u64,
    /// The subscriptions, by the request id that opened them.
    subscriptions: BTreeMap<u64, SpaceId>,
    subscribed: BTreeSet<SpaceId>,
    /// Spaces whose entries left a gap, to pull again in the next round,
    /// which runs at once.
    gaps: BTreeSet<SpaceId>,
    /// Whether every space was pulled, pushed and subscribed once.
    progress: bool,
    /// For each space whose log names a person key the member does not
    /// hold, when to fetch the person keys again and the wait after that
    /// (`person_keys::missing`).
    refetch: BTreeMap<SpaceId, (Instant, Duration)>,
    /// The spaces whose upload S3 refused, and when each pushes again
    /// (`upload`).
    uploads: Retries,
    /// What the upload of stored files keeps in this session (`files`).
    files: files::FileUploads,
    /// When the answer to the last message sent is due: [`ANSWER`] after
    /// its send began, so a send that cannot complete and an answer that
    /// does not come count against one bound (NOC-737).
    due: Instant,
    /// The pairing mailbox in this session (`mailbox`).
    mailbox: mailbox::Mailbox,
    /// The spaces whose genesis the relay did not admit on this
    /// connection: nothing more of them goes up until the next (NOC-984).
    not_admitted: BTreeSet<SpaceId>,
    /// Whether the relay added the member to a space during this round,
    /// after the round took its list of spaces: the round runs again
    /// before the session waits (NOC-1021).
    added: bool,
}

/// How long after a fetch that left a named person key missing the
/// session fetches again, the first time; each later wait doubles, up to
/// [`IDLE`]. A record follows its entry, which its writer pushed first,
/// so it is usually there a moment later (RFC 0007, "Keys and the
/// person-key store").
const REFETCH: Duration = Duration::from_millis(250);

/// Runs `f` on the database, unless it was dropped or the app paused
/// syncing, and tells the followers of the sync status.
fn with<R>(db: &Weak<Mutex<Inner>>, f: impl FnOnce(&mut Inner) -> R) -> Result<R, End> {
    let inner: Arc<Mutex<Inner>> = db.upgrade().ok_or(End::Dropped)?;
    let mut guard = lock(&inner);
    running(&guard)?;
    let result = f(&mut guard);
    guard.status.notify();
    Ok(result)
}

/// One connection to the relay at `url`, served until it ends.
pub(super) async fn session(
    db: &Weak<Mutex<Inner>>,
    url: &str,
    wake: &mut watch::Receiver<()>,
) -> End {
    let ws = match time::timeout(CONNECT, transport::connect(url)).await {
        Ok(Ok(ws)) => ws,
        Ok(Err(transport::Unopened::Refused)) => {
            let _ = with(db, |inner| {
                if let Some(sync) = inner.sync.as_mut() {
                    sync.error = Some(crate::texts::part::CONNECT_REFUSED.to_owned());
                }
            });
            return lost();
        }
        Ok(Err(transport::Unopened::Failed)) => {
            return ended(db, "connect", "the WebSocket handshake failed");
        }
        Err(_) => return ended(db, "connect", "no handshake within the connect bound"),
    };
    let mut session = Session::new(ws, db);
    if let Err(end) = session.authenticate().await {
        return end;
    }
    match session.serve(wake).await.err().unwrap_or(lost()) {
        End::Lost { retry_after, .. } => End::Lost {
            progress: session.progress,
            retry_after,
        },
        end @ (End::Dropped | End::Paused) => end,
    }
}

impl<'a, T: Transport> Session<'a, T> {
    /// A session over `ws` that has not authenticated yet.
    fn new(ws: T, db: &'a Weak<Mutex<Inner>>) -> Self {
        Session {
            ws,
            db,
            epoch: [0; 16],
            next_req: 0,
            subscriptions: BTreeMap::new(),
            subscribed: BTreeSet::new(),
            gaps: BTreeSet::new(),
            progress: false,
            refetch: BTreeMap::new(),
            uploads: Retries::default(),
            files: files::FileUploads::default(),
            due: Instant::now(),
            mailbox: mailbox::Mailbox::default(),
            not_admitted: BTreeSet::new(),
            added: false,
        }
    }

    /// hello, challenge, auth, welcome.
    async fn authenticate(&mut self) -> Result<(), End> {
        self.send(wire::hello()).await?;
        let (relay_id, nonce) = match self.answer_in_time().await? {
            Answer::Challenge { relay_id, nonce } => (relay_id, nonce),
            Answer::Error { code, .. } => return Err(self.failed(code)),
            other => return Err(self.ended("hello", format!("answered with {}", other.kind()))),
        };
        let digest = wire::auth_digest(&relay_id, &nonce);
        let auth = with(self.db, |inner| {
            let public = inner.member.public();
            let signature = SigningKey::from_bytes(inner.member.signing()).sign(&digest);
            wire::auth(public.signing, public.agreement, signature.to_bytes())
        })?;
        self.send(auth).await?;
        let (epoch, spaces) = match self.answer_in_time().await? {
            Answer::Welcome { epoch, spaces } => (epoch, spaces),
            Answer::Error { code, .. } => return Err(self.failed(code)),
            other => return Err(self.ended("auth", format!("answered with {}", other.kind()))),
        };
        self.epoch = epoch;
        with(self.db, |inner| {
            let known = inner.sync.as_ref().and_then(|sync| sync.epoch) == Some(epoch);
            apply::welcome(inner, epoch, &spaces)?;
            let sync = inner.sync.as_mut().expect("a database that syncs");
            sync.connection = Connection::Connected;
            sync.error = None;
            let who = super::trace::member_kind(inner);
            let epoch = match known {
                true => "the relay epoch it knew",
                false => "a relay epoch it did not know",
            };
            super::trace::held(inner, format_args!("connected as {who}, at {epoch}"));
            for state in inner.spaces.values_mut() {
                state.person_keys_fetched = false;
            }
            // The adds this device owes new members it answered through
            // the pairing mailbox, tried again on each connection (pm,
            // 2026-12-19, NOC-935).
            crate::pairing::add_owed(inner);
            Ok(())
        })?
        .map_err(|error: ncdb_core::view::Error| self.ended("welcome", error))
    }

    /// Records an error the relay ended the connection with.
    fn failed(&self, code: String) -> End {
        let _ = with(self.db, |inner| {
            if let Some(sync) = inner.sync.as_mut() {
                sync.error = Some(wire::mapped_code(&code));
            }
        });
        lost()
    }

    /// Syncs every space, then follows them until the connection ends.
    async fn serve(&mut self, wake: &mut watch::Receiver<()>) -> Result<(), End> {
        wake.mark_unchanged();
        let pairing = with(self.db, |inner| {
            inner.sync.as_ref().map(|sync| sync.mailbox.wake.clone())
        })?
        .ok_or(End::Dropped)?;
        let mut push = false;
        loop {
            // The spaces whose next wave of files is due: each has it once
            // in this turn of the loop, after every other space (NOC-1110).
            let waves = std::mem::take(&mut self.files.more);
            self.mailbox().await?;
            self.added = false;
            let gaps = std::mem::take(&mut self.gaps);
            for space in with(self.db, |inner| apply::spaces(inner))? {
                if !self.subscribed.contains(&space) {
                    self.space(space).await?;
                } else if gaps.contains(&space) {
                    // A pending push of the space waits for the pull, but
                    // is not dropped.
                    if self.pull(space).await? && push {
                        self.push(space).await?;
                    }
                } else if push && !waves.contains(&space) {
                    self.push(space).await?;
                }
            }
            push = false;
            // A newer account key the account space hands this device is
            // taken once its pulls are in (RFC 0010, "Losing a device").
            crate::account::take_new_key(self.db).await;
            // A space the relay stopped has its unconfirmed changes pushed
            // once more, so those it holds are confirmed (NOC-276).
            for space in with(self.db, |inner| apply::flushing(inner))? {
                self.push(space).await?;
                with(self.db, |inner| apply::flushed(inner, space))?;
            }
            self.progress = true;
            with(self.db, |inner| {
                if let Some(sync) = inner.sync.as_mut() {
                    sync.epoch_changed = false;
                }
            })?;
            // Merge rotations whose delay passed are written now; the
            // write wakes this loop, which pushes them.
            let due = with(self.db, |inner| merge::due(inner, Instant::now()))?;
            for space in due {
                with(self.db, |inner| merge::write(inner, space))?;
            }
            // Finalizes whose 7 days passed on this device are written now,
            // and finalizes the relay refused as too early are pushed again
            // (RFC 0008, "A provisional erasure in a space with one
            // account").
            let due = with(self.db, |inner| {
                finalize::due(inner, crate::clock::now_millis())
            })?;
            for (space, shred) in due {
                with(self.db, |inner| finalize::write(inner, space, shred))?;
            }
            let again = with(self.db, |inner| {
                finalize::retries_due(inner, Instant::now())
            })?;
            for space in again {
                self.push(space).await?;
            }
            for space in self.uploads_due() {
                self.push(space).await?;
            }
            for space in waves {
                if !self.files.more.contains(&space) {
                    self.push(space).await?;
                }
            }
            // The stored files `keep` and `save` wait for (RFC 0022).
            self.load_files().await?;
            // A person key the log names but the member does not hold, as
            // after an entry that announced a new person, is fetched again
            // (RFC 0009, "How a personal field reads": the object reads
            // again once the key arrives).
            let missing = with(self.db, |inner| {
                self.subscribed
                    .iter()
                    .copied()
                    .filter(|space| super::person_keys::missing(inner, *space))
                    .collect::<BTreeSet<_>>()
            })?;
            self.refetch.retain(|space, _| missing.contains(space));
            for space in missing {
                let now = Instant::now();
                match self.refetch.get(&space).copied() {
                    Some((at, _)) if at > now => {}
                    previous => {
                        self.fetch_person_keys(space).await?;
                        let wait = previous.map_or(REFETCH, |(_, wait)| (wait * 2).min(IDLE));
                        self.refetch.insert(space, (Instant::now() + wait, wait));
                    }
                }
            }
            let refetch = self.refetch.values().map(|(at, _)| *at).min();
            let uploads = self.uploads_next();
            let deadline = with(self.db, |inner| {
                let finalizes = finalize::next(inner, crate::clock::now_millis(), Instant::now());
                [merge::next(inner), finalizes, refetch, uploads]
                    .into_iter()
                    .flatten()
                    .min()
            })?;
            // A space the relay added the member to during the round, and a
            // gap an answer left during it, as the download links of a
            // subscription's large entries do, are synced by the next round
            // at once: on an idle connection the session would otherwise
            // wait for its next ping (NOC-1021, NOC-1057). Each round takes
            // every gap, so a space it no longer syncs keeps none.
            if self.added || !self.gaps.is_empty() {
                // A local write during the round is pushed by the next one,
                // so a run of rounds cannot hold it back.
                if wake.has_changed().unwrap_or(false) {
                    wake.mark_unchanged();
                    push = true;
                }
                continue;
            }
            // A space with more files to upload has its next wave at once,
            // after this loop read what arrived and took a local write
            // (NOC-1110).
            if !self.files.more.is_empty() {
                while let Ok(answer) = time::timeout(Duration::ZERO, self.recv()).await {
                    self.live(answer?)?;
                }
                if wake.has_changed().unwrap_or(false) {
                    wake.mark_unchanged();
                    push = true;
                }
                continue;
            }
            let idle = self.idle();
            tokio::select! {
                answer = self.recv() => self.live(answer?)?,
                changed = wake.changed() => match changed {
                    Ok(()) => push = true,
                    Err(_) => return Err(End::Dropped),
                },
                () = until(deadline) => {}
                () = pairing.notified() => {}
                () = time::sleep(idle) => {
                    let req = self.req();
                    self.send(wire::ping(req)).await?;
                    self.ask(req).await?;
                }
            }
        }
    }

    /// How long the session waits without a message before it sends
    /// `ping`: [`IDLE`], or what a test set.
    fn idle(&self) -> Duration {
        #[cfg(test)]
        {
            if let Some(idle) = self
                .db
                .upgrade()
                .and_then(|inner| lock(&inner).sync.as_ref().and_then(|sync| sync.idle))
            {
                return idle;
            }
        }
        IDLE
    }

    /// Pull, push and subscribe one space (RFC 0007, "Island mode"), with
    /// its control changes first when the member joins it (`join`).
    async fn space(&mut self, space: SpaceId) -> Result<(), End> {
        self.join(space).await?;
        if !self.pull(space).await? {
            return Ok(());
        }
        self.push(space).await?;
        self.fetch_person_keys(space).await?;
        let req = self.req();
        let after = with(self.db, |inner| apply::cursor(inner, space))?;
        self.send(wire::subscribe(req, space, self.epoch, after))
            .await?;
        self.subscriptions.insert(req, space);
        self.subscribed.insert(space);
        let answer = self.ask(req).await?;
        self.answer(space, answer)?;
        Ok(())
    }

    /// Pulls `space` from its cursor to the head. Returns whether the
    /// space is still synced.
    async fn pull(&mut self, space: SpaceId) -> Result<bool, End> {
        loop {
            let req = self.req();
            let after = with(self.db, |inner| apply::cursor(inner, space))?;
            self.send(wire::pull(req, space, self.epoch, after)).await?;
            match self.ask(req).await? {
                Answer::Entries { entries, head, .. } => {
                    let empty = entries.is_empty();
                    let (entries, missed) = large::fetch(entries).await;
                    self.entries(space, entries)?;
                    // A download that failed: the cursor stays before its
                    // entry, and the session backs off and pulls again.
                    if let Some(missed) = missed {
                        return Err(self.ended("pull", missed));
                    }
                    let cursor = with(self.db, |inner| {
                        apply::heard(inner, space, head);
                        apply::cursor(inner, space)
                    })?;
                    if cursor >= head || empty {
                        return Ok(true);
                    }
                    // A page that does not move the cursor would be asked
                    // for again and again: the relay is not serving the
                    // range, so the session ends and backs off.
                    if cursor == after {
                        return Err(self.ended(
                            "pull",
                            format!(
                                "the page did not move the cursor (after {after}, head {head})"
                            ),
                        ));
                    }
                }
                // A space the relay does not hold yet: the push of its
                // genesis creates it.
                Answer::Error { code, .. } if code == "unknown_space" => {
                    with(self.db, |inner| apply::heard(inner, space, 0))?;
                    return Ok(true);
                }
                answer => return self.answer(space, answer).map(|()| false),
            }
        }
    }

    /// Pushes every change of `space` the relay has not confirmed, in
    /// local order, in pushes that each fit one message, reading them a
    /// push at a time (`pages`).
    async fn push(&mut self, space: SpaceId) -> Result<(), End> {
        // A space whose finalize the relay found too early waits until its
        // push again is due (`finalize`).
        if with(self.db, |inner| finalize::waiting(inner, space))? {
            return Ok(());
        }
        // A space whose upload S3 refused waits until it is due again.
        if self.upload_waits(space) || self.not_admitted.contains(&space) {
            return Ok(());
        }
        // The push takes the changes the log holds now, and their stored
        // files go up first (RFC 0022, "Writing"): a change written while
        // they go up waits for the next push, and its own file.
        let pages::Bounds { mut after, through } =
            with(self.db, |inner| pages::bounds(inner, space))?
                .map_err(|error| self.ended("push", error))?;
        let Some((mut no_space, through)) = self.files_before_push(space, after, through).await?
        else {
            return Ok(());
        };
        let genesis = with(self.db, |inner| {
            inner
                .spaces
                .get(&space)
                .and_then(|state| state.checks.resolved().genesis())
        })?;
        'read: loop {
            let page = with(self.db, |inner| pages::next(inner, space, after, through))?
                .map_err(|error| self.ended("push", error))?;
            for (batch_ids, batch) in page.pushes {
                // A space the relay does not hold yet: its genesis goes up
                // alone, then the files, then the changes that name them.
                if no_space && Some(batch_ids[0]) != genesis {
                    match self.upload_files(space).await? {
                        files::Files::Ready => no_space = false,
                        files::Files::NoSpace => {}
                        files::Files::Later | files::Files::Blocked | files::Files::Wave => {
                            return Ok(());
                        }
                    }
                }
                let req = self.req();
                match &batch[..] {
                    [frame] if !wire::fits_a_push(frame) => {
                        let id = match self.upload(space, batch_ids[0], frame).await? {
                            Uploaded::Id(id) => id,
                            Uploaded::Refused => continue,
                            Uploaded::Stopped | Uploaded::Failed => return Ok(()),
                        };
                        self.send(wire::push_upload(req, space, &id)).await?;
                    }
                    _ => self.send(wire::push(req, space, &batch)).await?,
                }
                match self.ask(req).await? {
                    Answer::Pushed { results, .. } => {
                        let admitted = self.admitted(space, &batch, results).await?;
                        let stopped = with(self.db, |inner| {
                            let stopped =
                                apply::pushed(inner, space, &batch_ids, admitted.results)?;
                            match admitted.failed {
                                Some(reason) => {
                                    apply::not_admitted(inner, space, batch_ids[0], reason)
                                        .map(|()| stopped)
                                }
                                None => Ok(stopped),
                            }
                        })?
                        .map_err(|error| self.ended("pushed", error))?;
                        match stopped {
                            Some(code) if code == apply::TOO_EARLY => return Ok(()),
                            Some(code) => {
                                return Err(self.ended("push", format!("refused with {code}")));
                            }
                            None => {}
                        }
                        let first = batch_ids[0];
                        match with(self.db, |inner| again::genesis_pushed(inner, space, first))?
                            .map_err(|error| self.ended("pushed", error))?
                        {
                            again::Genesis::NotAdmitted => {
                                self.not_admitted.insert(space);
                                return Ok(());
                            }
                            again::Genesis::Admitted => {
                                // The changes it unblocked lie before
                                // `after`: the push reads from its start.
                                after = with(self.db, |inner| pages::bounds(inner, space))?
                                    .map_err(|error| self.ended("push", error))?
                                    .after;
                                continue 'read;
                            }
                            again::Genesis::Other => {}
                        }
                    }
                    answer => return self.answer(space, answer),
                }
            }
            if page.last {
                break;
            }
            after = page.after;
        }
        if no_space {
            self.upload_files(space).await?;
        }
        self.put_person_keys(space).await
    }

    /// Handles an answer about `space` that is not the one asked for: an
    /// error, or entries of a subscription.
    fn answer(&mut self, space: SpaceId, answer: Answer) -> Result<(), End> {
        match answer {
            Answer::Entries { entries, head, .. } => {
                // An entry that comes as a download link waits for a pull,
                // which fetches it: the space has a gap from there.
                let (entries, complete) = large::inline(entries);
                self.entries(space, entries)?;
                let cursor = with(self.db, |inner| {
                    apply::heard(inner, space, head);
                    apply::cursor(inner, space)
                })?;
                if cursor < head || !complete {
                    self.gaps.insert(space);
                } else {
                    with(self.db, |inner| apply::caught_up(inner, space))?;
                }
                Ok(())
            }
            Answer::Error {
                code,
                retry_after,
                removal,
                ..
            } => match code.as_str() {
                "not_member" | "removed_member" => {
                    // The member folds its own removal, as every member
                    // does, before it stops syncing the space (RFC 0008, "A
                    // member removed while offline who keeps writing").
                    // Both happen under one lock, so no reader sees the
                    // space without a role while the sync status does not
                    // yet report the code (NOC-402).
                    with(self.db, |inner| {
                        if let Some(removal) = removal {
                            apply::removal(inner, space, removal)?;
                        }
                        apply::stop(inner, space, code);
                        Ok::<(), ncdb_core::view::Error>(())
                    })?
                    .map_err(|error| self.ended("removal", error))
                }
                // No subscription while the relay does not hold the space.
                "unknown_space" => Ok(()),
                // The cursor points before a range the relay moved into
                // the archive, which this SDK cannot fetch: only this space
                // stops, and the session goes on with the others (NOC-630).
                apply::COMPACTED => {
                    self.subscribed.remove(&space);
                    self.subscriptions
                        .retain(|_, subscribed| *subscribed != space);
                    self.gaps.remove(&space);
                    with(self.db, |inner| apply::compacted(inner, space))
                }
                _ => {
                    let why = match retry_after {
                        Some(seconds) => format!("{code}, retry after {seconds} s"),
                        None => code.clone(),
                    };
                    self.ended("answer", why);
                    Err(End::Lost {
                        progress: false,
                        retry_after: retry_after.map(Duration::from_secs),
                    })
                }
            },
            _ => Ok(()),
        }
    }

    /// A message the relay sent on its own: live entries, the end of a
    /// subscription, or `added`. Entries of a space this session did not
    /// subscribe to are ignored: a relay sends them only by mistake, and
    /// folding them would make that space one the database syncs. A space
    /// the member was added to is synced by [`Session::serve`] next, as a
    /// space named in `welcome` is, before it waits again.
    fn live(&mut self, answer: Answer) -> Result<(), End> {
        let Some(answer) = self.mailbox_answer(answer)? else {
            return Ok(());
        };
        if let Answer::Added { space } = answer {
            if with(self.db, |inner| apply::added(inner, space))?
                .map_err(|error| self.ended("added", error))?
            {
                self.subscribed.remove(&space);
                self.added = true;
            }
            return Ok(());
        }
        let space = match &answer {
            Answer::Entries { space, .. } => {
                Some(*space).filter(|space| self.subscribed.contains(space))
            }
            other => other
                .req()
                .and_then(|req| self.subscriptions.get(&req).copied()),
        };
        match space {
            Some(space) => self.answer(space, answer),
            None => Ok(()),
        }
    }

    fn entries(&mut self, space: SpaceId, entries: Vec<wire::Entry>) -> Result<(), End> {
        // New changes may name files the relay did not hold: they are asked
        // for again.
        let gap = with(self.db, |inner| {
            inner.loads.asked_again(space);
            apply::entries(inner, space, entries)
        })?
        .map_err(|error| self.ended("entries", error))?;
        if gap {
            self.gaps.insert(space);
        }
        Ok(())
    }
}
