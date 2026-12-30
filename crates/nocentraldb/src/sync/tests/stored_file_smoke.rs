//! The smoke test of a stored file against a relay's file storage
//! (NOC-1011): one file end to end as a member's device moves it, with
//! the checks a browser and S3 add.
//!
//! 1. A part put with a wrong `x-amz-checksum-sha256` is refused, and the
//!    SDK puts it again with the right one.
//! 2. The file is committed before the change that names it goes up.
//! 3. A part's URL answers the CORS preflight of a page on another origin
//!    for a `PUT` with the checksum header.
//! 4. After a release, `keep` downloads the file; the download breaks once
//!    and goes on with a ranged `GET`, and the bytes check against the
//!    reference.
//!
//! [`against_a_local_relay`] runs it on every gate against the local relay
//! server, which answers as S3 does for checksums, CORS and ranges, also
//! when `NCDB_TEST_RELAY=lambda`: the Lambda harness serves parts on a port
//! of its own, which the test's hooks cannot name. [`against_the_relay_in_ncdb_smoke_relay`] is ignored: it runs only
//! when asked, against the relay whose URL `NCDB_SMOKE_RELAY` names, after
//! a deploy (`cargo test -p nocentraldb --lib stored_file_smoke --
//! --ignored`). Its account keeps its database and key file in the
//! directory `NCDB_SMOKE_DIR` names, outside the repository, so that it is
//! the same account on every run: a relay that admits accounts takes the
//! admission `NCDB_SMOKE_ADMISSION` gives, signed for that account. Without
//! one the test fails and names the account to sign it for.

use std::io::Cursor;

use super::super::http::preflight;
use super::super::http_faults::{self, Get, Mode};
use super::stored_files::{bytes, lock};
use super::support::*;
use crate::value::Value;
use crate::{Db, File, FileMeta, OpenOptions};

/// A file of two parts: 8 MiB and a rest.
const SIZE: usize = 8 * 1024 * 1024 + 300_000;

/// The origin of the page the preflight comes from.
const ORIGIN: &str = "https://app.example";

/// `future`'s output, or a panic naming `what` after a minute: a deployed
/// relay answers over the internet.
async fn within<F: std::future::Future>(what: &str, future: F) -> F::Output {
    tokio::time::timeout(std::time::Duration::from_secs(60), future)
        .await
        .unwrap_or_else(|_| panic!("{what}: not in time"))
}

/// Runs the smoke test on `db`, which syncs with a relay whose part and
/// file URLs name `ports`.
async fn smoke(db: &Db, ports: &[u16]) {
    let space = within("create a space", db.spaces().create())
        .await
        .expect("the relay takes a new space");
    for port in ports {
        http_faults::set(*port, Mode::BadChecksum(1));
    }
    let file: File = space
        .files()
        .add(
            Cursor::new(bytes(SIZE)),
            FileMeta::new(SIZE as u64).media_type("image/jpeg"),
        )
        .await
        .unwrap();
    let task = now(space.create("tasks", [("original", Value::from(file.clone()))]))
        .unwrap()
        .ids[0];
    eventually("the file is committed", || {
        space.status().current().files_waiting == 0
    })
    .await;

    // 1. The part with the wrong checksum was refused, then put again.
    let refused: Vec<u16> = ports
        .iter()
        .flat_map(|port| http_faults::refused(*port))
        .collect();
    assert_eq!(refused, vec![400], "the storage refuses a wrong checksum");
    let puts: Vec<(String, bool)> = ports
        .iter()
        .flat_map(|port| http_faults::puts(*port))
        .collect();
    assert_eq!(
        puts.iter().filter(|(_, went)| *went).count(),
        2,
        "both parts went up: {:?}",
        puts.iter().map(|(_, went)| went).collect::<Vec<_>>()
    );

    // 2. The change that names the file arrived after its commit: the
    //    relay holds both, so a release and a keep load the file.
    synced(db).await;

    // 3. A page on another origin may put a part.
    let (url, _) = &puts[0];
    let (status, head) = preflight(url, ORIGIN, "PUT", "x-amz-checksum-sha256")
        .await
        .expect("the preflight is answered");
    assert!((200..300).contains(&status), "preflight: {status}\n{head}");
    let head = head.to_ascii_lowercase();
    assert!(
        head.contains("access-control-allow-origin: *")
            || head.contains(&format!("access-control-allow-origin: {ORIGIN}")),
        "{head}"
    );
    assert!(head.contains("put"), "the preflight allows PUT: {head}");
    assert!(
        head.contains("x-amz-checksum-sha256"),
        "the preflight allows the checksum header: {head}"
    );

    // 4. A download that breaks goes on with a ranged GET.
    space.files().release(&file).await.unwrap();
    for port in ports {
        http_faults::set_get(*port, Get::BreakOnce(100_000));
    }
    within("keep", space.files().keep(&file)).await.unwrap();
    let starts: Vec<u64> = ports
        .iter()
        .flat_map(|port| http_faults::gets(*port))
        .collect();
    assert!(
        starts.len() >= 2 && starts[0] == 0 && starts[1] > 0,
        "a whole GET, then one from where it broke: {starts:?}"
    );
    let mut read = Vec::new();
    std::io::Read::read_to_end(&mut space.files().reader(&file).await.unwrap(), &mut read).unwrap();
    assert_eq!(read.len(), SIZE);
    assert!(read == bytes(SIZE), "the bytes check against the reference");
    let _ = task;
}

#[tokio::test(flavor = "multi_thread")]
async fn against_a_local_relay() {
    let relay = super::stored_files::parts_relay().await;
    let db = open_with(1, &relay.url(), &lock()).await;
    smoke(&db, &[relay.addr.port(), relay.proxy.addr.port()]).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "runs against a deployed relay when asked (NOC-1011)"]
async fn against_the_relay_in_ncdb_smoke_relay() {
    let url = std::env::var("NCDB_SMOKE_RELAY").expect("NCDB_SMOKE_RELAY names the relay");
    // A relay that admits accounts takes an admission signed for one
    // account, so the account stays the same from run to run: its database
    // and key file live in the directory `NCDB_SMOKE_DIR` names, outside the
    // repository.
    let dir = std::path::PathBuf::from(
        std::env::var("NCDB_SMOKE_DIR").expect("NCDB_SMOKE_DIR names a directory for the account"),
    );
    std::fs::create_dir_all(&dir).expect("the account's directory");
    let admission = std::env::var("NCDB_SMOKE_ADMISSION").ok();
    let mut options = OpenOptions::new(&lock())
        .path(dir.join("smoke"))
        .key_file(dir.join("smoke.keys"))
        .relay(&url);
    if let Some(admission) = admission.clone() {
        options = options.admission(move |_identity: String| {
            let admission = admission.clone();
            async move { Ok::<_, std::convert::Infallible>(admission) }
        });
    }
    let db = Db::open(options).await.expect("the test lock opens");
    if admission.is_none() {
        let identity = crate::admission::identity(&crate::db::lock(&db.inner));
        panic!(
            "no NCDB_SMOKE_ADMISSION: sign an admission for the account {} and give it",
            identity.as_deref().unwrap_or("(none yet)")
        );
    }
    // S3's URLs name no port: https, 443.
    smoke(&db, &[443]).await;
}
