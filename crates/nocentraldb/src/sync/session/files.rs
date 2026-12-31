//! Stored files on the way up (RFC 0022, "On a member", "Writing",
//! "Pushing when a file waits"; RFC 0007, "Stored files"; NOC-853): before
//! a space pushes, every stored file a write set in it and the relay has
//! not committed goes up, so a member that receives a change can load the
//! file it names at once.
//!
//! The upload runs in rounds. Each round asks `file-upload` for every file
//! still to go up; the relay answers a URL for each part it does not hold
//! yet, as many as fit into one message, or that it holds the file. The
//! parts of all files then go up together, at most [`AT_ONCE`] at a time,
//! and the next round asks again, so a part that failed, its URL expired
//! included, goes up under a fresh URL, and a broken upload resumes from
//! the parts still missing. A file whose parts are all up is committed
//! with `file-commit`, and its row noted committed.
//!
//! What becomes of a file that does not go up (pm, 2026-12-21, NOC-853):
//! a refusal of the file itself (`file_quota`, `file_too_large`,
//! `not_allowed`) lets the space push its changes without it, and the file
//! waits for the next push; a failure on the way (the network, a timeout,
//! `unavailable`, `rate_limited`, parts that keep failing) pushes nothing
//! of the space this time, and the space tries again after a wait. A file
//! the relay cannot take as it is (`file_mismatch`, `file_missing` at the
//! commit) or the store no longer holds whole is not tried again in this
//! session, and still counts as waiting.

use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;
use std::sync::{Mutex, Weak};
use std::task::Poll;

use base64::Engine;
use ncdb_core::ids::SpaceId;
use ncdb_core::sealed_file::{FileId, PART};
use sha2::{Digest, Sha256};

use super::super::http::{self, Failed};
use super::super::time::Instant;
use super::super::transport::Transport;
use super::super::wire::{self, Answer};
use super::upload::Retries;

/// A part's time where a put has one time for the whole request.
#[path = "part_time.rs"]
mod part_time;
use super::{End, Session, with};
use crate::db::Inner;

/// How many parts go up at once, across the files of a push (RFC 0009,
/// "Files": "in parallel, a few parts at a time"): at 8 MiB a part, 32 MiB
/// in memory at most.
const AT_ONCE: usize = 4;

/// How many rounds in a row may pass in which a file's parts fail and none
/// goes up, before the space waits.
const ROUNDS: u32 = 3;

/// A file's sealed size and the SHA-256 of each of its parts.
type Hashes = (u64, Vec<[u8; 32]>);

/// What the upload keeps in a session: each file's part hashes, so a file
/// is read and hashed once, the files it gave up on, how many parts go up
/// at once, and the spaces that wait after a failure on the way, apart
/// from the large changes' waits.
pub(super) struct FileUploads {
    hashes: BTreeMap<(SpaceId, FileId), Hashes>,
    pub(super) given_up: BTreeSet<(SpaceId, FileId)>,
    /// The code of each file the relay refused in the last upload of its
    /// space, which a move waiting for its copy ends with (NOC-954).
    pub(super) refused: BTreeMap<(SpaceId, FileId), String>,
    at_once: usize,
    pub(super) retries: Retries,
    /// The copies a move waits for that failed on the way, by their two
    /// spaces and file (NOC-954).
    pub(super) copies: Retries<(SpaceId, SpaceId, FileId)>,
    /// Whether this session served the loads of stored files once.
    pub(super) loads_seen: bool,
}

impl Default for FileUploads {
    fn default() -> Self {
        FileUploads {
            hashes: BTreeMap::new(),
            given_up: BTreeSet::new(),
            refused: BTreeMap::new(),
            at_once: AT_ONCE,
            retries: Retries::default(),
            copies: Retries::default(),
            loads_seen: false,
        }
    }
}

/// Whether the space's changes may go up now.
pub(super) enum Files {
    /// Every file went up, or waits on a refusal: the push goes on.
    Ready,
    /// The relay does not hold the space yet: its genesis goes up first.
    NoSpace,
    /// A failure on the way: nothing of the space goes up this time.
    Later,
    /// A failure on the way of some files, whose space waits before it
    /// tries them again: the changes before the first one that names a file
    /// not up yet go up, the others wait (RFC 0022, "Without a relay";
    /// NOC-1097).
    Blocked,
}

/// What the relay's code says about one file.
#[derive(Debug, PartialEq, Eq)]
enum Code {
    /// It refused the file itself, for the quota when `quota`: the file
    /// waits, and the changes go up.
    Refused { quota: bool },
    /// The file is lost here or to the relay: the changes go up, and it
    /// is not tried again in this session.
    GiveUp,
    /// The relay does not hold the space.
    NoSpace,
    /// A failure on the way: the space tries again after a wait.
    Later,
}

/// What the relay's code means for one file (pm, 2026-12-21, NOC-853).
fn code(code: &str) -> Code {
    match code {
        "file_quota" => Code::Refused { quota: true },
        // A refusal of the file itself, a code about the space or the
        // member, which the push itself then meets, and a relay that
        // knows no stored files, which must not hold syncing for good.
        "file_too_large"
        | "not_allowed"
        | "unsupported_version"
        | "unauthenticated"
        | "not_member"
        | "removed_member"
        | "unknown_request" => Code::Refused { quota: false },
        // Holding the change would hold the space for good.
        "file_mismatch" | "file_missing" => Code::GiveUp,
        "unknown_space" => Code::NoSpace,
        _ => Code::Later,
    }
}

/// One file on the way up in this call.
struct Upload {
    id: FileId,
    size: u64,
    hashes: Vec<[u8; 32]>,
    /// The parts that went up in this call.
    up: BTreeSet<u64>,
    /// Rounds in a row in which none of its parts went up.
    stuck: u32,
}

/// One part to put, with when its URL came.
struct Job {
    file: usize,
    n: u64,
    url: String,
    checksum: String,
    issued: Instant,
}

/// What became of one put.
struct Put {
    file: usize,
    n: u64,
    went: Went,
}

/// Whether a part went up.
#[derive(Debug, PartialEq)]
enum Went {
    Up,
    Failed(Failed),
    /// The store no longer holds the part.
    Gone,
    /// Not started: its URL had too little time left (NOC-1017). The next
    /// round asks for a fresh one; it counts as no failure.
    Aged,
}

/// What a round's puts did, by file: the parts that went up, the files
/// with a part up, with one that failed, and with one the store no longer
/// holds, and whether one failed on the way, as on a slow line.
#[derive(Debug, Default, PartialEq)]
struct Tally {
    up: Vec<(usize, u64)>,
    went_up: BTreeSet<usize>,
    failed: BTreeSet<usize>,
    gone: BTreeSet<usize>,
    slow: bool,
}

/// What `puts` did.
fn tally(puts: Vec<Put>) -> Tally {
    let mut tally = Tally::default();
    for put in puts {
        match put.went {
            Went::Up => {
                tally.up.push((put.file, put.n));
                tally.went_up.insert(put.file);
            }
            Went::Failed(failed) => {
                tally.slow |= failed == Failed::Network;
                tally.failed.insert(put.file);
            }
            Went::Gone => {
                tally.gone.insert(put.file);
            }
            Went::Aged => {}
        }
    }
    tally
}

impl<T: Transport> Session<'_, T> {
    /// Uploads and commits every stored file of `space` that waits, before
    /// the space pushes, and says whether its changes may go up.
    pub(super) async fn upload_files(&mut self, space: SpaceId) -> Result<Files, End> {
        let waiting = with(self.db, |inner| crate::stored_file::waiting(inner, space))?
            .map_err(|error| self.ended("files", error))?;
        let files: Vec<FileId> = waiting
            .iter()
            .copied()
            .filter(|id| !self.files.given_up.contains(&(space, *id)))
            .collect();
        self.files.refused.retain(|(at, _), _| *at != space);
        let mut uploads = Vec::with_capacity(files.len());
        for id in files {
            match self.hashes(space, id).await? {
                Some((size, hashes)) => uploads.push(Upload {
                    id,
                    size,
                    hashes,
                    up: BTreeSet::new(),
                    stuck: 0,
                }),
                // A file the store no longer holds whole has nothing to
                // upload.
                None => {
                    self.files.given_up.insert((space, id));
                }
            }
        }
        let mut quota = false;
        // A file that fails on the way waits, and the others still go up:
        // the file of a later change must not hold back an earlier one's.
        let mut failed = false;
        let mut wait = None;
        while !uploads.is_empty() {
            let mut jobs = Vec::new();
            let mut asked = Vec::with_capacity(uploads.len());
            let mut done = Vec::new();
            'files: for upload in uploads {
                #[cfg(test)]
                let (fails, rate_limited) = with(self.db, |inner| {
                    let test = &mut inner.loads.push_test;
                    test.asked += 1;
                    (test.fails_for.contains(&upload.id), test.rate_limited)
                })?;
                #[cfg(test)]
                if fails {
                    failed = true;
                    continue;
                }
                #[cfg(test)]
                if rate_limited {
                    failed = true;
                    wait = wait.max(Some(1));
                    continue;
                }
                let req = self.req();
                let message =
                    wire::file_upload(req, space, upload.id.0, upload.size, &upload.hashes);
                self.send(message).await?;
                let answer = self.ask(req).await?;
                // A part's URL ages from when the answer came (NOC-1017).
                let issued = Instant::now();
                match answer {
                    Answer::FileUpload { stored: true, .. } => done.push(upload),
                    Answer::FileUpload { parts, .. } if parts.is_empty() => done.push(upload),
                    Answer::FileUpload { parts, .. } => {
                        // A part that went up in this call and is asked
                        // for again, after a takeover of the upload or
                        // its sweep, would repeat without end: the space
                        // waits instead, and the file is kept.
                        if parts.iter().any(|(n, _)| upload.up.contains(n)) {
                            failed = true;
                            continue;
                        }
                        let file = asked.len();
                        for (n, url) in parts {
                            // A part the file does not have.
                            let Some(hash) =
                                usize::try_from(n).ok().and_then(|n| upload.hashes.get(n))
                            else {
                                jobs.retain(|job: &Job| job.file != file);
                                failed = true;
                                continue 'files;
                            };
                            let checksum = base64::engine::general_purpose::STANDARD.encode(hash);
                            jobs.push(Job {
                                file,
                                n,
                                url,
                                checksum,
                                issued,
                            });
                        }
                        asked.push(upload);
                    }
                    Answer::Error {
                        code: c,
                        retry_after,
                        ..
                    } => match code(&c) {
                        Code::Refused { quota: q } => {
                            quota |= q;
                            self.files.refused.insert((space, upload.id), c);
                        }
                        Code::GiveUp => {
                            self.files.given_up.insert((space, upload.id));
                        }
                        Code::NoSpace => return Ok(Files::NoSpace),
                        Code::Later => {
                            failed = true;
                            wait = wait.max(retry_after);
                        }
                    },
                    answer => {
                        self.answer(space, answer)?;
                        failed = true;
                    }
                }
            }
            for upload in done {
                match self.commit(space, upload.id).await? {
                    None => {}
                    Some(Code::Refused { quota: q }) => quota |= q,
                    Some(Code::GiveUp) => {
                        self.files.given_up.insert((space, upload.id));
                    }
                    Some(Code::NoSpace) => return Ok(Files::NoSpace),
                    Some(Code::Later) => failed = true,
                }
            }
            let puts = put_all(self.db.clone(), space, &asked, jobs, self.files.at_once).await?;
            let Tally {
                up,
                went_up,
                failed: failed_parts,
                gone,
                slow,
            } = tally(puts);
            for (file, n) in up {
                asked[file].up.insert(n);
            }
            // A slow line: one part at a time from now on.
            if slow {
                self.files.at_once = 1;
            }
            uploads = Vec::with_capacity(asked.len());
            for (file, mut upload) in asked.into_iter().enumerate() {
                // A file whose part the store no longer holds is lost
                // here, as one it no longer holds whole.
                if gone.contains(&file) {
                    self.files.given_up.insert((space, upload.id));
                    continue;
                }
                if went_up.contains(&file) {
                    upload.stuck = 0;
                } else if failed_parts.contains(&file) {
                    upload.stuck += 1;
                    if upload.stuck >= ROUNDS {
                        failed = true;
                        continue;
                    }
                }
                uploads.push(upload);
            }
        }
        if failed {
            self.later(space, wait);
            return Ok(Files::Blocked);
        }
        // Every file of the space went up, or waits on a refusal: the
        // quota is reported while a file waits on it.
        with(self.db, |inner| match quota {
            true => inner.loads.quota.insert(space),
            false => inner.loads.quota.remove(&space),
        })?;
        self.files.retries.cleared(space);
        #[cfg(test)]
        if with(self.db, |inner| {
            let test = &mut inner.loads.push_test;
            test.stopped += u32::from(test.stop_after_files);
            test.stop_after_files
        })? {
            return Ok(Files::Later);
        }
        Ok(Files::Ready)
    }

    /// Whether `space` waits after S3 refused the upload of a large change
    /// or one of its stored files failed on the way.
    pub(super) fn upload_waits(&self, space: SpaceId) -> bool {
        let now = Instant::now();
        self.uploads.waiting(space, now) || self.files.retries.waiting(space, now)
    }

    /// The spaces whose wait after a refused upload ended; each is due once.
    pub(super) fn uploads_due(&mut self) -> Vec<SpaceId> {
        let mut due = self.uploads.due(Instant::now());
        due.extend(self.files.retries.due(Instant::now()));
        due
    }

    /// When the next wait after a refused upload ends, or the next stored
    /// file whose load did not finish is tried again.
    pub(super) fn uploads_next(&self) -> Option<Instant> {
        let files = self
            .files
            .retries
            .next()
            .into_iter()
            .chain(self.files.copies.next());
        let loads = with(self.db, |inner| inner.loads.next_due()).ok().flatten();
        self.uploads
            .next()
            .into_iter()
            .chain(files)
            .chain(loads)
            .min()
    }

    /// The stored files a push of `space` sends before its changes (RFC
    /// 0022, "Writing"): whether the relay does not hold the space yet, and
    /// the local position of the last change the push may carry, after
    /// `after` and at most `through`; while a file fails on the way, the one
    /// before the first change that names a file not up yet
    /// (`push_order`). `None` when nothing of the space goes up this time.
    pub(super) async fn files_before_push(
        &mut self,
        space: SpaceId,
        after: u64,
        through: u64,
    ) -> Result<Option<(bool, u64)>, End> {
        Ok(match self.upload_files(space).await? {
            Files::Ready => Some((false, through)),
            Files::NoSpace => Some((true, through)),
            Files::Later => None,
            Files::Blocked => {
                let skipped: BTreeSet<FileId> = (self.files.given_up.iter())
                    .chain(self.files.refused.keys())
                    .filter(|(at, _)| *at == space)
                    .map(|(_, id)| *id)
                    .collect();
                let last = with(self.db, |inner| {
                    let waiting: BTreeSet<FileId> = crate::stored_file::waiting(inner, space)?
                        .into_iter()
                        .filter(|id| !skipped.contains(id))
                        .collect();
                    super::super::push_order::last_pushable(inner, space, after, through, &waiting)
                })?
                .map_err(|error| self.ended("files", error))?;
                Some((false, last))
            }
        })
    }

    /// A failure on the way: the space pushes nothing now and tries again
    /// after a wait that doubles, and at least the `retry_after` seconds
    /// the relay asked for (RFC 0007, "The errors").
    fn later(&mut self, space: SpaceId, retry_after: Option<u64>) -> Files {
        self.files.retries.refused(space);
        if let Some(secs) = retry_after {
            self.files
                .retries
                .at_least(space, std::time::Duration::from_secs(secs));
        }
        Files::Later
    }

    /// Commits the file `id` of `space`, whose parts are all up: `None`
    /// once the relay holds it, or what its code says.
    async fn commit(&mut self, space: SpaceId, id: FileId) -> Result<Option<Code>, End> {
        let req = self.req();
        self.send(wire::file_commit(req, space, id.0)).await?;
        match self.ask(req).await? {
            Answer::FileCommitted { .. } => {
                with(self.db, |inner| {
                    inner.view.note_stored_file_committed(space, id)
                })?
                .map_err(|error| self.ended("file-commit", error))?;
                self.files.hashes.remove(&(space, id));
                Ok(None)
            }
            Answer::Error { code: c, .. } => {
                let code = code(&c);
                if let Code::Refused { .. } = code {
                    self.files.refused.insert((space, id), c);
                }
                Ok(Some(code))
            }
            answer => {
                self.answer(space, answer)?;
                Ok(Some(Code::Later))
            }
        }
    }

    /// The sealed size and the part hashes of the file `id` of `space`, or
    /// `None` when the store does not hold it whole. Each part is read
    /// under the database's lock and hashed outside it, once a session.
    async fn hashes(&mut self, space: SpaceId, id: FileId) -> Result<Option<Hashes>, End> {
        if let Some(known) = self.files.hashes.get(&(space, id)) {
            return Ok(Some(known.clone()));
        }
        let size = with(self.db, |inner| {
            inner.files.as_ref()?;
            Some(inner.view.stored_file(space, id).ok()??.sealed_size)
        })?;
        let Some(size) = size else {
            return Ok(None);
        };
        // In a browser the file's handle stays open while its parts are read.
        let _prepared = prepared(self.db, &[id], space).await?;
        let mut hashes = Vec::new();
        for n in 0..size.div_ceil(PART as u64) {
            let Some(part) = read_part(self.db, space, id, n)? else {
                return Ok(None);
            };
            hashes.push(Sha256::digest(&part).into());
            // Another task, a write included, takes the lock in between.
            super::super::time::yield_now().await;
        }
        self.files
            .hashes
            .insert((space, id), (size, hashes.clone()));
        Ok(Some((size, hashes)))
    }
}

/// The store prepared for reading the files `ids` of `space`; a file
/// whose handle cannot be opened now reads as not held.
async fn prepared(
    db: &Weak<Mutex<Inner>>,
    ids: &[FileId],
    space: SpaceId,
) -> Result<Option<crate::stored_file::Prepared>, End> {
    let inner = db.upgrade().ok_or(End::Dropped)?;
    let names = ids
        .iter()
        .flat_map(|id| crate::stored_file::names_of(space, *id))
        .collect();
    Ok(crate::stored_file::prepare(&inner, names).await.ok())
}

/// Part `n` of the file `id` of `space`, read under the database's lock,
/// or `None` when the store does not hold it.
fn read_part(
    db: &Weak<Mutex<Inner>>,
    space: SpaceId,
    id: FileId,
    n: u64,
) -> Result<Option<Vec<u8>>, End> {
    with(db, |inner| {
        inner.files.as_ref()?.read_part(space, id, n).ok()
    })
}

/// Whether a part's URL ages: where a put has one time for the whole
/// request, as in a browser, a part gets what its URL has left, and a later
/// part of a round whose URL has too little left is not started
/// (`part_time`, NOC-1017). Natively each step of a put has an idle
/// timeout, and a part starts as before.
const AGES: bool = cfg!(target_arch = "wasm32");

/// Puts every part of `jobs`, at most `at_once` at a time, reading each
/// part only when its put begins. Where URLs age ([`AGES`]), a later part
/// whose URL has too little time left goes to the next round, unread.
async fn put_all(
    db: Weak<Mutex<Inner>>,
    space: SpaceId,
    uploads: &[Upload],
    jobs: Vec<Job>,
    at_once: usize,
) -> Result<Vec<Put>, End> {
    // In a browser the files' handles stay open while their parts go up.
    let ids: Vec<FileId> = uploads.iter().map(|upload| upload.id).collect();
    let _prepared = prepared(&db, &ids, space).await?;
    let mut queue = jobs.into_iter();
    let mut running = Vec::new();
    let mut puts = Vec::new();
    let mut ended = None;
    let mut started = false;
    std::future::poll_fn(|cx| {
        loop {
            while running.len() < at_once {
                let Some(job) = queue.next() else { break };
                let valid = part_time::valid_for(&job.url);
                let aged = job.issued.elapsed();
                if AGES && !part_time::may_start(valid, aged, !started) {
                    puts.push(Put {
                        file: job.file,
                        n: job.n,
                        went: Went::Aged,
                    });
                    continue;
                }
                let time = part_time::time_for(valid, aged);
                match read_part(&db, space, uploads[job.file].id, job.n) {
                    Ok(Some(part)) => {
                        started = true;
                        running.push(Box::pin(put(job, part, time)));
                    }
                    Ok(None) => puts.push(Put {
                        file: job.file,
                        n: job.n,
                        went: Went::Gone,
                    }),
                    Err(end) => {
                        ended = Some(end);
                        return Poll::Ready(());
                    }
                }
            }
            let before = running.len();
            running.retain_mut(|put: &mut Pin<Box<_>>| match put.as_mut().poll(cx) {
                Poll::Ready(done) => {
                    puts.push(done);
                    false
                }
                Poll::Pending => true,
            });
            if running.is_empty() && queue.len() == 0 {
                return Poll::Ready(());
            }
            if running.len() == before {
                return Poll::Pending;
            }
        }
    })
    .await;
    match ended {
        Some(end) => Err(end),
        None => Ok(puts),
    }
}

/// Puts one part, which may take `time` where a put has one time for the
/// whole request.
async fn put(job: Job, part: Vec<u8>, time: std::time::Duration) -> Put {
    let went = match http::put_part(&job.url, &part, &job.checksum, time).await {
        Ok(()) => Went::Up,
        Err(failed) => Went::Failed(failed),
    };
    Put {
        file: job.file,
        n: job.n,
        went,
    }
}

#[cfg(test)]
mod tests {
    use super::{Code, code};

    #[test]
    fn a_refusal_of_the_file_lets_the_change_go_up_and_anything_else_holds_the_space() {
        assert_eq!(code("file_quota"), Code::Refused { quota: true });
        for refused in [
            "file_too_large",
            "not_allowed",
            "unsupported_version",
            "unauthenticated",
            "not_member",
            "removed_member",
            // A relay without stored files must not hold syncing for good.
            "unknown_request",
        ] {
            assert_eq!(code(refused), Code::Refused { quota: false }, "{refused}");
        }
        for lost in ["file_mismatch", "file_missing"] {
            assert_eq!(code(lost), Code::GiveUp, "{lost}");
        }
        assert_eq!(code("unknown_space"), Code::NoSpace);
        for held in [
            "unavailable",
            "rate_limited",
            "malformed",
            "bad_record",
            "not_a_code",
        ] {
            assert_eq!(code(held), Code::Later, "{held}");
        }
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod round_tests;
