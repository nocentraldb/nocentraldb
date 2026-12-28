//! The reported device's history (NOC-1060), on disk: an import written
//! offline into five spaces, with persons whose names are personal (one
//! person key each, as in NOC-1025) and inline previews up to 256 KiB; a
//! first connection that confirms part of it and is cut; the database
//! closed and opened again, as after an app restart; then the relay comes
//! back. The device must sync everything, and no session may end.
//! `NOC1060_CHANGES` sets the number of tasks (default 1,000),
//! `NOC1060_PERSONS` the persons (default 300), `NOC1060_FIRST` how many
//! changes the first connection confirms (default a sixth).

use std::time::{Duration, Instant};

use ncdb_core::model_lock::{ModelLock, Person as Whom};

use super::support::*;
use crate::InlineFile;
use crate::db::lock;
use crate::db::{Db, OpenOptions};
use crate::keys::{Keys, Secrets};
use crate::sync::Connection;
use crate::value::Value;

const ME: Who = 1;
const SPACES: usize = 5;

fn env(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(default)
}

/// The test model with personal project names and task titles, and an
/// inline `tasks.preview`.
pub(crate) fn model() -> String {
    let text = LOCK.replacen(
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "preview": { "inline": true, "rule": 1, "since": 1, "type": "ncdb/file" },"#,
        1,
    );
    let mut lock = ModelLock::from_json(&text).unwrap();
    let field = |lock: &mut ModelLock, c: &str, f: &str| {
        lock.collections
            .get_mut(c)
            .unwrap()
            .fields
            .get_mut(f)
            .unwrap()
            .personal
            .replace(Whom::Itself);
    };
    field(&mut lock, "projects", "name");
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

async fn open_at(dir: &TempDir, url: &str) -> Db {
    let key_file = dir.0.join("member.key");
    if !key_file.exists() {
        let keys = Keys::of_account(Secrets::new([ME; 32], [ME ^ 0x80; 32]), account());
        std::fs::write(&key_file, keys.encode()).unwrap();
    }
    let options = OpenOptions::new(&model())
        .path(dir.0.join("data"))
        .key_file(key_file)
        .relay(url);
    Db::open(options).await.expect("the lock opens")
}

fn preview(i: usize, size: usize) -> InlineFile {
    let bytes: Vec<u8> = (0..size).map(|j| ((j * 31 + i * 17) % 251) as u8).collect();
    InlineFile::new(bytes, "image/webp").unwrap()
}

/// Persons first, each with a personal name, then tasks round-robin,
/// every tenth with a preview, each task's title personal to a person.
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

fn ends(db: &Db) -> Vec<String> {
    lock(&db.inner)
        .sync
        .as_ref()
        .map(|sync| sync.ends.clone())
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_partly_synced_import_syncs_after_the_database_opens_again() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let tasks = env("NOC1060_CHANGES", 1_000);
    let persons = env("NOC1060_PERSONS", 300);
    let wait = Duration::from_secs(env("NOC1060_WAIT", 300) as u64);

    relay.proxy.cut();
    let db = open_at(&dir, &relay.url()).await;
    let started = Instant::now();
    import(&db, persons, tasks).await;
    let total = db.sync().current().unconfirmed;
    eprintln!("wrote {total} changes in {:?}", started.elapsed());

    // A first connection confirms part of it, then the network is cut.
    let first = env("NOC1060_FIRST", total as usize / 6) as u64;
    relay.proxy.restore();
    let started = Instant::now();
    while db.sync().current().unconfirmed > total - first {
        assert!(
            started.elapsed() < wait,
            "the first connection confirmed too little"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    relay.proxy.cut();
    let left = db.sync().current().unconfirmed;
    eprintln!("first connection: {} confirmed, {left} left", total - left);
    eprintln!("ends so far: {:?}", ends(&db));
    drop(db);
    tokio::time::sleep(Duration::from_millis(500)).await;

    // The app starts again.
    let db = open_at(&dir, &relay.url()).await;
    eprintln!("reopened: {:?}", db.sync().current());
    relay.proxy.restore();
    let started = Instant::now();
    let mut last = db.sync().current().connection;
    let mut connected = 0;
    let status = loop {
        let status = db.sync().current();
        if status.connection != last {
            if status.connection == Connection::Connected {
                connected += 1;
            }
            eprintln!(
                "{:>6} ms {:?} unconfirmed={} error={:?}",
                started.elapsed().as_millis(),
                status.connection,
                status.unconfirmed,
                status.error
            );
            last = status.connection;
        }
        if status.connection == Connection::Connected && status.unconfirmed == 0 {
            break status;
        }
        if started.elapsed() > wait {
            break status;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    // The attempts while the relay was still cut end at `connect`.
    let ended: Vec<String> = ends(&db)
        .into_iter()
        .filter(|line| !line.contains("ended at connect:"))
        .collect();
    eprintln!(
        "after {:?}: {connected} connected, ends {ended:?}",
        started.elapsed()
    );
    assert!(ended.is_empty(), "sessions ended: {ended:?}");
    assert_eq!(status.unconfirmed, 0, "{status:?}");
    assert_eq!(status.refused, 0, "{status:?}");
}
