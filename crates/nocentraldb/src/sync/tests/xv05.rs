//! NOC-1060 cross-version reproduction, half one, at v0.5.0-beta.1: an
//! import into five spaces with personal names and inline previews,
//! written offline, then synced through the Lambda harness until it
//! stalls; the device's and the relay's files stay in `NOC1060_OUT`.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use ncdb_core::model_lock::{ModelLock, Person as Whom};

use super::relay_support::TempDir;
use super::support::*;
use crate::InlineFile;
use crate::db::{Db, OpenOptions};
use crate::keys::{Keys, Secrets};
use crate::value::Value;

const ME: Who = 1;
const SPACES: usize = 5;

fn env(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(default)
}

pub(crate) fn model() -> String {
    let text = LOCK.replacen(
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "preview": { "inline": true, "rule": 1, "since": 1, "type": "ncdb/file" },"#,
        1,
    );
    let mut lock = ModelLock::from_json(&text).unwrap();
    lock.collections
        .get_mut("projects")
        .unwrap()
        .fields
        .get_mut("name")
        .unwrap()
        .personal = Some(Whom::Itself);
    lock.collections
        .get_mut("tasks")
        .unwrap()
        .fields
        .get_mut("title")
        .unwrap()
        .personal = Some(Whom::Link("project".into()));
    lock.model.hash = lock.compute_hash();
    lock.to_json().to_string()
}

async fn open_at(dir: &std::path::Path, url: &str) -> Db {
    let key_file = dir.join("member.key");
    if !key_file.exists() {
        std::fs::create_dir_all(dir).unwrap();
        let keys = Keys::of_account(Secrets::new([ME; 32], [ME ^ 0x80; 32]), account());
        std::fs::write(&key_file, keys.encode()).unwrap();
    }
    let options = OpenOptions::new(&model())
        .path(dir.join("data"))
        .key_file(key_file)
        .relay(url);
    Db::open(options).await.expect("the lock opens")
}

fn preview(i: usize, size: usize) -> InlineFile {
    let bytes: Vec<u8> = (0..size).map(|j| ((j * 31 + i * 17) % 251) as u8).collect();
    InlineFile::new(bytes, "image/webp").unwrap()
}

async fn import(db: &Db, persons: usize, tasks: usize) {
    let spaces: Vec<_> = (0..SPACES)
        .map(|_| now(db.spaces().create()).unwrap())
        .collect();
    let mut people: Vec<Vec<crate::ObjectId>> = vec![Vec::new(); SPACES];
    for p in 0..persons {
        let s = p % SPACES;
        let name = format!("Person {p:05}");
        let id = spaces[s]
            .create("projects", [("name", Value::from(name.as_str()))])
            .await
            .unwrap()
            .ids[0];
        people[s].push(id);
    }
    let sizes = [1024, 8 * 1024, 21 * 1024, 30 * 1024, 100 * 1024, 256 * 1024];
    for i in 0..tasks {
        let s = i % SPACES;
        let title = format!("note {i}");
        let mut fields = vec![("title", Value::from(title.as_str()))];
        if let Some(person) = people[s].get(i % people[s].len().max(1)) {
            fields.push(("project", Value::from(*person)));
        }
        if i % 10 == 0 {
            fields.push((
                "preview",
                Value::from(preview(i, sizes[(i / 10) % sizes.len()])),
            ));
        }
        spaces[s].create("tasks", fields).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn noc_1060_write_and_stall_on_0_5() {
    let out = std::path::PathBuf::from(std::env::var("NOC1060_OUT").expect("NOC1060_OUT"));
    let device = out.join("device");
    let relay_dir = TempDir(out.join("relay"));
    std::fs::create_dir_all(&relay_dir.0).unwrap();
    // Offline: a port nobody listens on.
    let db = open_at(&device, "ws://127.0.0.1:9").await;
    let started = Instant::now();
    import(
        &db,
        env("NOC1060_PERSONS", 2134),
        env("NOC1060_CHANGES", 13383),
    )
    .await;
    let total = db.sync().current().unconfirmed;
    eprintln!("0.5 wrote {total} changes in {:?}", started.elapsed());
    drop(db);
    tokio::time::sleep(Duration::from_millis(500)).await;

    let allowed = BTreeSet::from([account().verifying_key().to_bytes()]);
    let addr = serve_on(&relay_dir, allowed, None, true).await;
    let db = open_at(&device, &format!("ws://{addr}")).await;
    let mut last = u64::MAX;
    let mut since = Instant::now();
    let started = Instant::now();
    loop {
        let status = db.sync().current();
        if status.unconfirmed != last {
            eprintln!("{:>6} ms {:?}", started.elapsed().as_millis(), status);
            last = status.unconfirmed;
            since = Instant::now();
        }
        if status.unconfirmed == 0
            || since.elapsed() > Duration::from_secs(env("NOC1060_STALL", 30) as u64)
        {
            eprintln!("0.5 end: {status:?}");
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(db);
    tokio::time::sleep(Duration::from_millis(500)).await;
    std::mem::forget(relay_dir);
}
