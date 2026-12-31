//! The puts of a round of parts (RFC 0022, "Writing"): reading each part
//! only when its put begins, at most a few at a time.

use std::pin::Pin;
use std::sync::{Mutex, Weak};
use std::task::Poll;

use ncdb_core::ids::SpaceId;
use ncdb_core::sealed_file::FileId;

use super::super::super::http;
use super::super::{End, with};
use super::{Job, Put, Upload, Went, part_time};
use crate::db::Inner;

/// The store prepared for reading the files `ids` of `space`; a file
/// whose handle cannot be opened now reads as not held.
pub(super) async fn prepared(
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
pub(super) fn read_part(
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
/// part only when its put begins. A later part whose URL has too little
/// time left goes to the next round, unread (`part_time`): in a browser a
/// part gets what its URL has left (NOC-1017), and natively a part on a
/// slow line can take minutes, so a late one would send its bytes to a URL
/// that ran out (NOC-1106).
pub(super) async fn put_all(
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
                let valid = job.valid;
                let aged = job.issued.elapsed();
                if !part_time::may_start(valid, aged, !started) {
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
