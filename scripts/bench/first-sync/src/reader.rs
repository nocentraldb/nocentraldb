//! `first-sync reader`: a fresh device of its own account, on disk, the
//! Rust SDK's public API only. It writes `invitation <text>`, waits for
//! `go` once the writer added it, then syncs and writes `result <json>`
//! once its copy of the space caught up with the relay's head.
//!
//! ```text
//! first-sync reader --lock <lock> --relay <url> --dir <dir> --space <id>
//!                   --tasks <id,id,...>
//! ```

use std::io::{BufRead, Write};
use std::str::FromStr;
use std::time::{Duration, Instant};

use nocentraldb::{Db, ObjectId, OpenOptions, RichText, SpaceId};

use crate::args::Args;
use crate::bridged::now;
use crate::memory::{digest, disk_bytes, peak_mb, rss_mb};

/// How often the reader looks at its space's status.
const POLL: Duration = Duration::from_millis(5);

pub fn run(args: &Args) {
    let lock = std::fs::read_to_string(args.get("lock")).expect("the lock reads");
    let dir = std::path::PathBuf::from(args.get("dir"));
    let space_id = SpaceId::from_str(args.get("space")).expect("a space id");
    let tasks: Vec<ObjectId> = args
        .get("tasks")
        .split(',')
        .map(|id| ObjectId::from_str(id).expect("an object id"))
        .collect();
    let options = OpenOptions::new(&lock)
        .path(dir.join("db"))
        .key_file(dir.join("keys"))
        .relay(args.get("relay"));
    let db = now(Db::open(options)).expect("the database opens");
    now(db.sync().pause());
    let invitation = now(db.invitation());
    let mut out = std::io::stdout().lock();
    writeln!(out, "invitation {invitation}").expect("stdout");
    out.flush().expect("stdout");
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).expect("stdin");
    assert_eq!(line.trim(), "go", "the runner says go");

    let before = rss_mb();
    let started = Instant::now();
    now(db.sync().resume());
    let mut seen = None;
    let status = loop {
        if let Ok(space) = now(db.spaces().get(space_id)) {
            seen.get_or_insert(started.elapsed());
            let status = space.status().current();
            if status.initial_sync_complete && status.behind == 0 {
                break status;
            }
        }
        if started.elapsed() > Duration::from_secs(7200) {
            panic!("the space did not sync within two hours");
        }
        std::thread::sleep(POLL);
    };
    let synced = started.elapsed();
    let peak = peak_mb();
    let after = rss_mb();

    let space = now(db.spaces().get(space_id)).expect("the space");
    let read_started = Instant::now();
    let mut markdown = Vec::new();
    for task in &tasks {
        let object = now(space.get("tasks", *task))
            .expect("a read")
            .expect("the task");
        let body: Option<RichText> = object.get("body").expect("a rich-text body");
        markdown.push(body.map(|b| b.markdown().to_owned()).unwrap_or_default());
    }
    let read = read_started.elapsed();
    now(db.sync().pause());
    let parked: u64 = status.parked.values().sum();
    let rejected: u64 = status.rejected.values().sum();
    writeln!(
        out,
        r#"result {{"seenSeconds":{:.3},"syncSeconds":{:.3},"readSeconds":{:.3},"rssBeforeMb":{before:.1},"rssAfterMb":{after:.1},"peakMb":{peak:.1},"diskBytes":{},"parked":{parked},"rejected":{rejected},"digest":"{}"}}"#,
        seen.unwrap_or_default().as_secs_f64(),
        synced.as_secs_f64(),
        read.as_secs_f64(),
        disk_bytes(&dir.join("db")),
        digest(markdown.iter().map(String::as_str)),
    )
    .expect("stdout");
    out.flush().expect("stdout");
}
