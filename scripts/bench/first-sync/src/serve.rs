//! `first-sync serve`: starts the relay (ncdb-relay on SQLite) and a writer
//! that fills one space with rich-text changes of the measured shape, then
//! adds the fresh devices the runner asks for, one command per line.
//!
//! ```text
//! first-sync serve --lock <lock> --relay-bin <ncdb-relay> --dir <dir>
//!                  --changes <n> --per-doc <n> [--seed <n>]
//! ```
//!
//! Once every change is on the relay it writes `ready <json>`; then
//! `add <invitation>` adds the invitation's device as a reader, writes one
//! more change behind the addition and answers `ok` once the relay holds
//! both; `quit` ends it.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::str::FromStr;
use std::time::{Duration, Instant};

use nocentraldb::Invitation;
use nocentraldb::bridge::cbor::Value;

use crate::args::Args;
use crate::bridged::{Bridged, as_text, as_unsigned, field, map, text};
use crate::memory::digest;
use crate::typing::Typist;

/// The relay process, ended when this is dropped.
struct Relay(Child);

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A port no one listens on now.
fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    listener.local_addr().expect("an address").port()
}

/// Starts the relay on `port`, allowing the writer's account; returns once
/// it listens.
fn start_relay(bin: &str, dir: &str, port: u16, invitation: &str) -> Relay {
    let mut child = Command::new(bin)
        .args(["--database", &format!("{dir}/relay.sqlite")])
        .args(["--listen", &format!("127.0.0.1:{port}")])
        .args(["--allow-invitation", invitation])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("ncdb-relay starts");
    let out = child.stdout.take().expect("its stdout");
    let mut lines = BufReader::new(out).lines();
    loop {
        match lines.next() {
            Some(Ok(line)) if line.contains("ws://") => break,
            Some(Ok(_)) => continue,
            _ => panic!("ncdb-relay ended before it listened"),
        }
    }
    // Its stdout is drained on a thread, so it never blocks on a full pipe.
    std::thread::spawn(move || for _ in lines {});
    Relay(child)
}

/// Waits until the relay confirmed `change`.
fn confirmed(writer: &mut Bridged, change: &str) {
    let started = Instant::now();
    loop {
        let args = map(vec![("change", text(change))]);
        if writer.ok("sync.isConfirmed", args) == Value::Bool(true) {
            return;
        }
        if started.elapsed() > Duration::from_secs(3600) {
            panic!("the relay did not confirm {change} within an hour");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What the relay's log of the bench holds: frames, their bytes, and the
/// smallest, median and largest frame.
fn log_stats(dir: &str) -> String {
    let conn = rusqlite::Connection::open(format!("{dir}/relay.sqlite")).expect("the relay db");
    let mut sizes: Vec<u64> = conn
        .prepare("SELECT length(frame) FROM log ORDER BY length(frame)")
        .expect("a query")
        .query_map([], |row| row.get::<_, i64>(0))
        .expect("rows")
        .map(|size| size.expect("a size") as u64)
        .collect();
    sizes.sort_unstable();
    let total: u64 = sizes.iter().sum();
    let at = |i: usize| sizes.get(i).copied().unwrap_or(0);
    format!(
        r#"{{"frames":{},"bytes":{total},"smallest":{},"median":{},"largest":{}}}"#,
        sizes.len(),
        at(0),
        at(sizes.len() / 2),
        at(sizes.len().saturating_sub(1)),
    )
}

pub fn run(args: &Args) {
    let lock = std::fs::read_to_string(args.get("lock")).expect("the lock reads");
    let dir = args.get("dir");
    let changes: u64 = args.number("changes");
    let per_doc: u64 = args.number("per-doc").max(1);
    let seed: u64 = args.number_or("seed", 632);
    let port = free_port();
    let url = format!("ws://127.0.0.1:{port}");

    let mut writer = Bridged::new();
    writer.ok(
        "open",
        map(vec![
            ("lock", text(&lock)),
            ("inMemory", Value::Bool(true)),
            ("relay", text(&url)),
        ]),
    );
    writer.ok("sync.pause", map(vec![]));
    let invitation = as_text(field(&writer.ok("invitation", map(vec![])), "text"));
    let _relay = start_relay(args.get("relay-bin"), dir, port, &invitation);
    writer.ok("sync.resume", map(vec![]));

    let space = writer.ok("spaces.create", map(vec![]));
    let started = Instant::now();
    let (mut written, mut last, mut tasks, mut minutes, mut chars) =
        (0, String::new(), vec![], 0.0, 0);
    while written < changes {
        let created = writer.ok(
            "write",
            map(vec![
                ("space", space.clone()),
                (
                    "ops",
                    Value::Array(vec![map(vec![
                        ("op", text("create")),
                        ("collection", text("tasks")),
                        (
                            "values",
                            map(vec![("title", text(&format!("Note {}", tasks.len())))]),
                        ),
                    ])]),
                ),
            ]),
        );
        let Some(Value::Array(ids)) = field(&created, "ids") else {
            panic!("a create without ids: {created:?}");
        };
        let task = ids[0].clone();
        let opened = writer.ok(
            "richText.open",
            map(vec![
                ("space", space.clone()),
                ("collection", text("tasks")),
                ("id", task.clone()),
                ("field", text("body")),
            ]),
        );
        let lease = as_unsigned(field(&opened, "lease"));
        let client = as_unsigned(field(&opened, "client"));
        let mut typist = Typist::new(client, seed + tasks.len() as u64);
        let this_doc = per_doc.min(changes - written);
        for _ in 0..this_doc {
            let update = typist.next_update();
            let answer = writer.ok(
                "richText.write",
                map(vec![
                    ("lease", Value::Unsigned(lease)),
                    ("update", Value::Bytes(update)),
                ]),
            );
            last = as_text(field(&answer, "change"));
            written += 1;
            if written % 5000 == 0 {
                eprintln!(
                    "first-sync serve: {written} of {changes} written, {:.0} s",
                    started.elapsed().as_secs_f64()
                );
            }
        }
        writer.ok(
            "richText.close",
            map(vec![("lease", Value::Unsigned(lease))]),
        );
        minutes += typist.minutes();
        chars += typist.chars;
        tasks.push(task);
    }
    let wrote = started.elapsed().as_secs_f64();
    confirmed(&mut writer, &last);
    let pushed = started.elapsed().as_secs_f64();

    let mut markdown = Vec::new();
    for task in &tasks {
        let object = writer.ok(
            "get",
            map(vec![
                ("space", space.clone()),
                ("collection", text("tasks")),
                ("id", task.clone()),
            ]),
        );
        markdown.push(as_text(field(
            field(&object, "fields").expect("fields"),
            "body",
        )));
    }
    let document_bytes: usize = markdown.iter().map(String::len).sum();
    let ids: Vec<String> = tasks
        .iter()
        .map(|t| format!("\"{}\"", as_text(Some(t))))
        .collect();
    let mut out = std::io::stdout().lock();
    writeln!(
        out,
        r#"ready {{"relay":"{url}","space":"{}","tasks":[{}],"changes":{written},"perDoc":{per_doc},"typedMinutes":{minutes:.1},"chars":{chars},"markdownBytes":{document_bytes},"digest":"{}","writeSeconds":{wrote:.1},"pushedSeconds":{pushed:.1},"log":{}}}"#,
        as_text(Some(&space)),
        ids.join(","),
        digest(markdown.iter().map(String::as_str)),
        log_stats(dir),
    )
    .expect("stdout");
    out.flush().expect("stdout");

    for line in std::io::stdin().lock().lines() {
        let line = line.expect("stdin");
        let words: Vec<&str> = line.split_whitespace().collect();
        let answer = match words.as_slice() {
            ["quit"] => break,
            ["add", invitation] => add(&mut writer, &space, &tasks[0], invitation),
            _ => Err(format!("unknown command: {line}")),
        };
        match answer {
            Ok(()) => writeln!(out, "ok"),
            Err(why) => writeln!(out, "err {why}"),
        }
        .expect("stdout");
        out.flush().expect("stdout");
    }
}

/// Adds the invitation's device as a reader, with the fingerprint the
/// invitation itself carries (a person would compare it), then writes one
/// change behind it and waits until the relay holds both: the push keeps
/// local order.
fn add(writer: &mut Bridged, space: &Value, task: &Value, invitation: &str) -> Result<(), String> {
    let fingerprint = Invitation::from_str(invitation)
        .map_err(|e| format!("{e}"))?
        .fingerprint()
        .to_string();
    writer.call(
        "members.add",
        map(vec![
            ("space", space.clone()),
            ("invitations", Value::Array(vec![text(invitation)])),
            ("role", text("reader")),
            ("fingerprint", text(&fingerprint)),
        ]),
    )?;
    let marker = writer.call(
        "write",
        map(vec![
            ("space", space.clone()),
            (
                "ops",
                Value::Array(vec![map(vec![
                    ("op", text("update")),
                    ("collection", text("tasks")),
                    ("id", task.clone()),
                    ("values", map(vec![("title", text("Note 0, shared"))])),
                ])]),
            ),
        ]),
    )?;
    confirmed(writer, &as_text(field(&marker, "change")));
    Ok(())
}
