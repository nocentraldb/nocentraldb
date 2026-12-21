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
use super::super::transport::Transport;
use super::super::wire::{self, Answer};
use super::{End, Session, lost, with};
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
/// is read and hashed once, the files it gave up on, and how many parts go
/// up at once.
pub(super) struct FileUploads {
    hashes: BTreeMap<(SpaceId, FileId), Hashes>,
    given_up: BTreeSet<(SpaceId, FileId)>,
    at_once: usize,
}

impl Default for FileUploads {
    fn default() -> Self {
        FileUploads {
            hashes: BTreeMap::new(),
            given_up: BTreeSet::new(),
            at_once: AT_ONCE,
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
}

/// What the relay's code says about one file.
#[derive(Debug, PartialEq, Eq)]
enum Code {
    /// It refused the file itself, for the quota when `quota`: the file
    /// waits, and the changes go up.
    Refused { quota: bool },
    /// The relay cannot take the file as it is: it is not tried again in
    /// this session.
    GiveUp,
    /// The relay does not hold the space.
    NoSpace,
    /// A failure on the way: the space tries again after a wait.
    Later,
}

fn code(code: &str) -> Code {
    match code {
        "file_quota" => Code::Refused { quota: true },
        "file_mismatch" | "file_missing" => Code::GiveUp,
        "unknown_space" => Code::NoSpace,
        "unavailable" | "rate_limited" => Code::Later,
        // `file_too_large`, `not_allowed`, and a code about the space or
        // the member, which the push itself then meets.
        _ => Code::Refused { quota: false },
    }
}

/// One file on the way up in this call.
struct Upload {
    id: FileId,
    size: u64,
    hashes: Vec<[u8; 32]>,
    /// The parts that went up in this call.
    up: BTreeSet<u64>,
    /// Rounds in a row in which a part failed and none went up.
    stuck: u32,
}

/// One part to put.
struct Job {
    file: usize,
    n: u64,
    url: String,
    checksum: String,
}

/// What became of one put.
struct Put {
    file: usize,
    n: u64,
    went: Result<(), Failed>,
}

impl<T: Transport> Session<'_, T> {
    /// Uploads and commits every stored file of `space` that waits, before
    /// the space pushes, and says whether its changes may go up.
    pub(super) async fn upload_files(&mut self, space: SpaceId) -> Result<Files, End> {
        let waiting = with(self.db, |inner| crate::stored_file::waiting(inner, space))?
            .map_err(|_| lost())?;
        let files: Vec<FileId> = waiting
            .iter()
            .copied()
            .filter(|id| !self.files.given_up.contains(&(space, *id)))
            .collect();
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
        while !uploads.is_empty() {
            let mut jobs = Vec::new();
            let mut asked = Vec::with_capacity(uploads.len());
            let mut done = Vec::new();
            for upload in uploads {
                let req = self.req();
                let message =
                    wire::file_upload(req, space, upload.id.0, upload.size, &upload.hashes);
                self.send(message).await?;
                match self.ask(req).await? {
                    Answer::FileUpload { stored: true, .. } => done.push(upload),
                    Answer::FileUpload { parts, .. } if parts.is_empty() => done.push(upload),
                    Answer::FileUpload { parts, .. } => {
                        // A part that went up in this call and is asked
                        // for again would repeat without end: the file
                        // waits instead.
                        if parts.iter().any(|(n, _)| upload.up.contains(n)) {
                            continue;
                        }
                        let file = asked.len();
                        for (n, url) in parts {
                            let Some(hash) =
                                usize::try_from(n).ok().and_then(|n| upload.hashes.get(n))
                            else {
                                continue;
                            };
                            let checksum = base64::engine::general_purpose::STANDARD.encode(hash);
                            jobs.push(Job {
                                file,
                                n,
                                url,
                                checksum,
                            });
                        }
                        asked.push(upload);
                    }
                    Answer::Error { code: c, .. } => match code(&c) {
                        Code::Refused { quota: q } => quota |= q,
                        Code::GiveUp => {
                            self.files.given_up.insert((space, upload.id));
                        }
                        Code::NoSpace => return Ok(Files::NoSpace),
                        Code::Later => return Ok(self.later(space)),
                    },
                    answer => {
                        self.answer(space, answer)?;
                        return Ok(self.later(space));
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
                    Some(Code::Later) => return Ok(self.later(space)),
                }
            }
            let puts = put_all(self.db.clone(), space, &asked, jobs, self.files.at_once).await?;
            let mut failed = BTreeSet::new();
            for put in puts {
                match put.went {
                    Ok(()) => {
                        asked[put.file].up.insert(put.n);
                    }
                    Err(went) => {
                        // A slow line: one part at a time from now on.
                        if went == Failed::Network {
                            self.files.at_once = 1;
                        }
                        failed.insert(put.file);
                    }
                }
            }
            uploads = Vec::with_capacity(asked.len());
            for (file, mut upload) in asked.into_iter().enumerate() {
                if failed.contains(&file) {
                    upload.stuck += 1;
                    if upload.stuck >= ROUNDS {
                        return Ok(self.later(space));
                    }
                } else {
                    upload.stuck = 0;
                }
                uploads.push(upload);
            }
        }
        let left = with(self.db, |inner| {
            let left = crate::stored_file::waiting(inner, space).map(|w| w.is_empty());
            if quota {
                inner.file_quota.insert(space);
            } else if matches!(left, Ok(true)) {
                inner.file_quota.remove(&space);
            }
            left
        })?;
        left.map_err(|_| lost())?;
        self.uploads.cleared(space);
        Ok(Files::Ready)
    }

    /// A failure on the way: the space pushes nothing now and tries again
    /// after a wait.
    fn later(&mut self, space: SpaceId) -> Files {
        self.uploads.refused(space);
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
                .map_err(|_| lost())?;
                self.files.hashes.remove(&(space, id));
                Ok(None)
            }
            Answer::Error { code: c, .. } => Ok(Some(code(&c))),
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

/// Puts every part of `jobs`, at most `at_once` at a time, reading each
/// part only when its put begins.
async fn put_all(
    db: Weak<Mutex<Inner>>,
    space: SpaceId,
    uploads: &[Upload],
    jobs: Vec<Job>,
    at_once: usize,
) -> Result<Vec<Put>, End> {
    let mut queue = jobs.into_iter();
    let mut running = Vec::new();
    let mut puts = Vec::new();
    let mut ended = None;
    std::future::poll_fn(|cx| {
        loop {
            while running.len() < at_once {
                let Some(job) = queue.next() else { break };
                match read_part(&db, space, uploads[job.file].id, job.n) {
                    Ok(Some(part)) => running.push(Box::pin(put(job, part))),
                    Ok(None) => puts.push(Put {
                        file: job.file,
                        n: job.n,
                        went: Err(Failed::Size),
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

/// Puts one part.
async fn put(job: Job, part: Vec<u8>) -> Put {
    let went = http::put_part(&job.url, &part, &job.checksum).await;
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
        for held in ["unavailable", "rate_limited", "malformed", "bad_record", "not_a_code"] {
            assert_eq!(code(held), Code::Later, "{held}");
        }
    }
}
