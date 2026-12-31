//! An `add` above a browser's cache limit (RFC 0022, "Large files in a
//! browser"; RFC 0009, "The cache limit in a browser"; NOC-1084): the file
//! goes up as it is read, with no sealed copy in the member's store.
//!
//! The upload request names the file id and every part's hash before the
//! first part goes up, so the file is read twice
//! (`ncdb_core::file_passes`). The first pass learns the plan; the second
//! seals the file again with the same key and nonces and hands out each
//! part only once its hash is the plan's. Each such part is put before the
//! next bytes are taken, and stays in memory until its put went up: a
//! retried part, or one put on a fresh URL, is that same checked part,
//! never a sealing without the check. At most one part is held, and one
//! fills: about 17 MiB for a file of 1 GiB, with the plan's nonces and
//! hashes.
//!
//! The add needs the relay: offline it is refused with `Unavailable` at
//! once. A put or an ask that fails on the way is tried again after a wait
//! that doubles, up to 10 s, and the add ends with `Unavailable` two
//! minutes after the first failure of that put or ask, whatever the relay
//! answers in between. A
//! commit the relay refuses for the quota is `FileQuota`. A file that
//! changed between the two readings is `InvalidValue`, with no part of the
//! changed part sent. In each case nothing is returned and nothing is
//! written: the parts already up are dropped by the relay when the
//! unfinished upload expires. An add dropped midway, as when its tab
//! closes, ends the same way.

use std::collections::BTreeMap;
use std::time::Duration;

use base64::Engine;
use ncdb_core::file_passes::{FirstPass, Part, Plan, Reseal, SecondPass};
use ncdb_core::file_reference::{DEFAULT_MEDIA_TYPE, FileReference};
use ncdb_core::ids::SpaceId;
use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file::LARGEST;

use super::{File, FileMeta, Holder};
use crate::db::lock;
use crate::error::{Error, ErrorCode};
use crate::file_adds::{AddAnswer, AddAsk, AddFailed, AddWanted};
use crate::handle::Shared;
use crate::sync::time::Instant;

/// How long a put or an ask goes on failing before the add ends, from its
/// first failure (pm, 2026-12-31). A broken connection resumes within the
/// call while this lasts; a part that went up, or an ask the relay
/// answered, ends its own loop, so nothing needs to start it again.
const FAILING: Duration = Duration::from_secs(120);

/// The first wait after a failure on the way; it doubles each time, up to
/// [`LONGEST_WAIT`].
const FIRST_WAIT: Duration = Duration::from_secs(1);

/// The longest wait between two tries.
const LONGEST_WAIT: Duration = Duration::from_secs(10);

/// While the database cannot reach the relay, how often the add looks
/// again.
const OFFLINE_LOOK: Duration = Duration::from_millis(250);

/// An add of one file above the cache limit, read twice.
pub(crate) struct LargeAdd {
    inner: Shared,
    space: SpaceId,
    size: u64,
    key: FileKey,
    stage: Stage,
    /// How long a put or an ask may go on failing: [`FAILING`], or less in
    /// a test.
    failing: Duration,
}

enum Stage {
    First(Box<FirstPass>),
    Second(Box<Second>),
    /// The add ended: every later call fails.
    Ended,
}

/// The second reading: the plan, the pass, and the URLs of the parts the
/// relay lacks, as they came.
struct Second {
    plan: Plan,
    /// Taken by the end of the add.
    pass: Option<SecondPass>,
    urls: BTreeMap<u64, (String, Instant)>,
    /// The relay held every part already.
    stored: bool,
}

/// How long a put or an ask of an add may go on failing.
fn failing_for(inner: &Shared) -> Duration {
    #[cfg(test)]
    if let Some(failing) = lock(inner).loads.push_test.large_add_failing {
        return failing;
    }
    let _ = inner;
    FAILING
}

/// `Unavailable` while the relay cannot be reached: the add needs it.
fn unavailable(text: &str) -> Error {
    Error::new(ErrorCode::Unavailable, text)
}

fn reseal(end: Reseal) -> Error {
    let text = match end {
        Reseal::Length => crate::texts::error::STORED_FILE_ADD_LENGTH.to_owned(),
        Reseal::Changed { part } => crate::texts::error::stored_file_changed(part),
    };
    Error::new(ErrorCode::InvalidValue, text)
}

impl LargeAdd {
    /// Begins the add of a file of `size` bytes into `space`. A file above
    /// 1 GiB is `FileTooLarge`; a database without a relay, or one that
    /// cannot reach it now, `Unavailable`.
    pub(crate) fn begin(inner: &Shared, space: SpaceId, size: u64) -> Result<LargeAdd, Error> {
        if size > LARGEST {
            return Err(Error::new(
                ErrorCode::FileTooLarge,
                crate::texts::error::stored_file_too_large(LARGEST, size),
            ));
        }
        {
            let guard = lock(inner);
            match guard.sync.as_ref().map(|sync| sync.connection) {
                Some(crate::sync::Connection::Connected) => {}
                Some(_) => return Err(unavailable(crate::texts::error::STORED_FILE_OFFLINE)),
                None => return Err(unavailable(crate::texts::error::STORED_FILE_NEEDS_RELAY)),
            }
        }
        let key = FileKey::generate();
        let first = FirstPass::new(&key, size).map_err(|_| {
            Error::new(
                ErrorCode::FileTooLarge,
                crate::texts::error::stored_file_too_large(LARGEST, size),
            )
        })?;
        Ok(LargeAdd {
            inner: inner.clone(),
            space,
            size,
            key,
            stage: Stage::First(Box::new(first)),
            failing: failing_for(inner),
        })
    }

    /// The space the add was begun in.
    pub(crate) fn space(&self) -> SpaceId {
        self.space
    }

    /// The file's size, which the add was begun with.
    pub(crate) fn size(&self) -> u64 {
        self.size
    }

    /// Whether the second reading has begun.
    pub(crate) fn second_begun(&self) -> bool {
        matches!(self.stage, Stage::Second(_))
    }

    fn ended(&mut self) -> Error {
        self.stage = Stage::Ended;
        Error::new(
            ErrorCode::InvalidValue,
            crate::texts::error::STORED_FILE_ADD_ENDED,
        )
    }

    /// Takes the next bytes of the first reading.
    pub(crate) fn push_first(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let Stage::First(first) = &mut self.stage else {
            return Err(self.ended());
        };
        if first.push(bytes).is_err() {
            self.stage = Stage::Ended;
            return Err(reseal(Reseal::Length));
        }
        Ok(())
    }

    /// Ends the first reading, and asks the relay for the URLs of the
    /// parts; the second reading begins.
    pub(crate) async fn second(&mut self) -> Result<(), Error> {
        let Stage::First(_) = &self.stage else {
            return Err(self.ended());
        };
        let Stage::First(first) = std::mem::replace(&mut self.stage, Stage::Ended) else {
            unreachable!("matched above");
        };
        let plan = first.finish().map_err(|_| reseal(Reseal::Length))?;
        let pass = Some(SecondPass::new(&self.key, &plan));
        let mut second = Second {
            plan,
            pass,
            urls: BTreeMap::new(),
            stored: false,
        };
        self.ask_urls(&mut second).await?;
        self.stage = Stage::Second(Box::new(second));
        Ok(())
    }

    /// Takes the next bytes of the second reading, and puts each part they
    /// complete before it answers.
    pub(crate) async fn push_second(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let Stage::Second(_) = &self.stage else {
            return Err(self.ended());
        };
        let Stage::Second(mut second) = std::mem::replace(&mut self.stage, Stage::Ended) else {
            unreachable!("matched above");
        };
        let Some(pass) = second.pass.as_mut() else {
            return Err(self.ended());
        };
        let parts = pass.push(bytes).map_err(reseal)?;
        for part in parts {
            self.put(&mut second, part).await?;
        }
        self.stage = Stage::Second(second);
        Ok(())
    }

    /// Puts the last parts, commits the file, and returns it, `Remote` on
    /// this device: the store holds no copy of it.
    pub(crate) async fn finish(mut self, meta: FileMeta) -> Result<File, Error> {
        let Stage::Second(mut second) = std::mem::replace(&mut self.stage, Stage::Ended) else {
            return Err(self.ended());
        };
        let Some(pass) = second.pass.take() else {
            return Err(self.ended());
        };
        for part in pass.finish().map_err(reseal)? {
            self.put(&mut second, part).await?;
        }
        let id = second.plan.id();
        match self.ask(AddAsk::Commit { id }).await? {
            AddAnswer::Committed | AddAnswer::Stored | AddAnswer::Parts(_) => {}
        }
        let holder = {
            let inner = lock(&self.inner);
            Holder::of(&inner, self.space)
        };
        let reference = FileReference {
            id,
            key: self.key,
            size: self.size,
            media_type: meta
                .media_type
                .unwrap_or_else(|| DEFAULT_MEDIA_TYPE.to_owned()),
            name: meta.name,
        };
        Ok(File::from_reference(reference, holder))
    }

    /// Asks the relay for the URLs of the parts it lacks.
    async fn ask_urls(&mut self, second: &mut Second) -> Result<(), Error> {
        let ask = AddAsk::Upload {
            id: second.plan.id(),
            size: second.plan.sealed_size(),
            hashes: second.plan.parts().to_vec(),
        };
        let issued = Instant::now();
        match self.ask(ask).await? {
            AddAnswer::Stored | AddAnswer::Committed => second.stored = true,
            AddAnswer::Parts(parts) => {
                second.urls = parts
                    .into_iter()
                    .map(|(n, url)| (n, (url, issued)))
                    .collect();
            }
        }
        Ok(())
    }

    /// Puts `part`, checked against the plan, to its URL; a URL that is
    /// missing or has too little time left is asked for again first, which
    /// counts as no failure, and a part the relay no longer lacks is done. A
    /// put that fails is tried again with the same part, on a fresh URL,
    /// after a wait, until [`FAILING`] passed since its first failure: the
    /// relay answering for new URLs does not stop that time.
    async fn put(&mut self, second: &mut Second, part: Part) -> Result<(), Error> {
        let Some(hash) = usize::try_from(part.index)
            .ok()
            .and_then(|n| second.plan.parts().get(n))
        else {
            return Err(reseal(Reseal::Changed { part: part.index }));
        };
        let checksum = base64::engine::general_purpose::STANDARD.encode(hash);
        let mut failing = Failing::new(self.failing);
        loop {
            if second.stored {
                return Ok(());
            }
            let fresh = second
                .urls
                .get(&part.index)
                .is_some_and(|(url, issued)| crate::sync::large_put::fresh(url, *issued));
            if !fresh {
                self.ask_urls(second).await?;
                // The relay answers the parts it lacks, from the first; it
                // holds every part before this one, which went up in order.
                if second.stored || !second.urls.contains_key(&part.index) {
                    return Ok(());
                }
            }
            let Some((url, issued)) = second.urls.remove(&part.index) else {
                continue;
            };
            if crate::sync::large_put::put_part(&url, &part.bytes, &checksum, issued).await {
                return Ok(());
            }
            failing.wait(None).await?;
        }
    }

    /// Asks the session for `ask`, and the relay through it. While the
    /// database cannot reach the relay, the ask waits for it; a failure on
    /// the way, a connection that ended, or no answer at all, is asked
    /// again after a wait. Each ends the add once [`FAILING`] passed since
    /// the first of them; an answer ends the loop.
    async fn ask(&mut self, ask: AddAsk) -> Result<AddAnswer, Error> {
        let mut failing = Failing::new(self.failing);
        loop {
            let reply = {
                let mut inner = lock(&self.inner);
                match inner.sync.as_ref().map(|sync| sync.connection) {
                    None => return Err(unavailable(crate::texts::error::STORED_FILE_NEEDS_RELAY)),
                    Some(crate::sync::Connection::Connected) => {
                        let (wanted, reply) = AddWanted::new(self.space, ask.clone());
                        inner.loads.adds.push(wanted);
                        crate::sync::wake(&inner);
                        Some(reply)
                    }
                    Some(_) => None,
                }
            };
            // Offline: only the time passes, a short wait at a time.
            let Some(reply) = reply else {
                failing.offline().await?;
                continue;
            };
            let after = match crate::sync::time::timeout(failing.left(), reply).await {
                Ok(Ok(Ok(answer))) => return Ok(answer),
                Ok(Ok(Err(AddFailed::Refused((code, message))))) => {
                    return Err(Error::new(code, message));
                }
                Ok(Ok(Err(AddFailed::Later(after)))) => after,
                // The database closed.
                Ok(Err(_)) => {
                    return Err(unavailable(crate::texts::error::STORED_FILE_ADD_CLOSED));
                }
                // No answer in time: a failure like the others.
                Err(_) => None,
            };
            failing.wait(after).await?;
        }
    }
}

/// The failures of one put or one ask in a row: since when, and the next
/// wait.
struct Failing {
    /// How long they may go on.
    limit: Duration,
    /// The first of them, once there was one.
    since: Option<Instant>,
    wait: Duration,
}

impl Failing {
    fn new(limit: Duration) -> Failing {
        Failing {
            limit,
            since: None,
            wait: FIRST_WAIT,
        }
    }

    /// What is left of the time these failures may go on; all of it before
    /// the first.
    fn left(&self) -> Duration {
        self.since.map_or(self.limit, |since| {
            self.limit.saturating_sub(since.elapsed())
        })
    }

    /// Notes a failure, and `Unavailable` once they went on for their time.
    fn failed(&mut self) -> Result<Duration, Error> {
        let since = *self.since.get_or_insert_with(Instant::now);
        match self.limit.checked_sub(since.elapsed()) {
            Some(left) if !left.is_zero() => Ok(left),
            _ => Err(unavailable(crate::texts::error::STORED_FILE_UPLOAD_BROKE)),
        }
    }

    /// Waits after a failure: the next wait, at least the `after` seconds
    /// the relay asked for, never past the end of the time; the wait
    /// doubles, up to [`LONGEST_WAIT`].
    async fn wait(&mut self, after: Option<u64>) -> Result<(), Error> {
        let left = self.failed()?;
        let least = Duration::from_secs(after.unwrap_or(0));
        crate::sync::time::sleep(self.wait.max(least).min(left)).await;
        self.wait = (self.wait * 2).min(LONGEST_WAIT);
        Ok(())
    }

    /// Waits a short while for the connection, which counts as failing.
    async fn offline(&mut self) -> Result<(), Error> {
        let left = self.failed()?;
        crate::sync::time::sleep(OFFLINE_LOOK.min(left)).await;
        Ok(())
    }
}
