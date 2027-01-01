//! `read_page`: how long a page of an index takes to read, natively, with
//! the Rust SDK (NOC-1099). An example of the SDK, not part of it; it uses
//! only the SDK's public API.
//!
//! ```text
//! cargo run --release --locked -p nocentraldb --example read_page -- [--items <n>] [--page <n>] [--personal]
//! ```
//!
//! It opens a new database without a relay, writes `items` records of six
//! fields into one space (8,100 by default), and reads them through the
//! index `byPriority`, a page of `page` objects at a time (1,000 by
//! default): three times the first page, then every page to the end. It
//! reports the time of each read and per object read. With `--personal`,
//! the tasks' titles are personal to their project, one project for all
//! (NOC-1104); the lock is changed with the core's `model_lock`, the rest
//! is the SDK's public API.

#[allow(dead_code)]
#[path = "bulk_import/device.rs"]
mod device;
#[allow(dead_code)]
#[path = "bulk_import/import.rs"]
mod import;

use std::process::ExitCode;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: read_page [--items <n>] [--page <n>] [--personal]";

/// What the command line asks for.
struct Args {
    items: u64,
    page: usize,
    personal: bool,
}

fn parse(mut args: impl Iterator<Item = String>) -> Option<Args> {
    let mut parsed = Args {
        items: 8_100,
        page: 1_000,
        personal: false,
    };
    while let Some(arg) = args.next() {
        if arg == "--personal" {
            parsed.personal = true;
            continue;
        }
        let value = args.next()?;
        match arg.as_str() {
            "--items" => parsed.items = value.parse().ok().filter(|&n| n > 0)?,
            "--page" => parsed.page = value.parse().ok().filter(|&n| n > 0)?,
            _ => return None,
        }
    }
    Some(parsed)
}

/// The tests' lock with `tasks.title` personal to the task's project.
fn personal_lock() -> String {
    use ncdb_core::model_lock::{ModelLock, Person};
    let mut lock = ModelLock::from_json(device::LOCK).expect("the tests' lock");
    lock.collections
        .get_mut("tasks")
        .and_then(|tasks| tasks.fields.get_mut("title"))
        .expect("tasks.title")
        .personal = Some(Person::Link("project".into()));
    lock.model.hash = lock.compute_hash();
    lock.to_json().to_string()
}

/// Writes `items` tasks into `space`, a hundred to a change; with
/// `project`, each links it, so that its personal title is sealed to it.
async fn write(
    space: &nocentraldb::Space,
    items: u64,
    project: Option<nocentraldb::ObjectId>,
) -> Result<Duration, String> {
    let start = Instant::now();
    let mut next = 0;
    while next < items {
        let end = (next + 100).min(items);
        space
            .write(|tx| {
                for i in next..end {
                    let mut fields: Vec<_> = import::fields(i).into_iter().collect();
                    if let Some(project) = project {
                        fields.push(("project", nocentraldb::Value::from(project)));
                    }
                    tx.create("tasks", fields)?;
                }
                Ok(())
            })
            .await
            .map_err(|e| format!("write {next}..{end}: {e}"))?;
        next = end;
    }
    Ok(start.elapsed())
}

fn per_object(took: Duration, objects: usize) -> String {
    let ms = took.as_secs_f64() * 1000.0;
    format!(
        "{ms:8.1} ms for {objects:5} objects, {:.3} ms each",
        ms / objects.max(1) as f64
    )
}

async fn run(
    Args {
        items,
        page,
        personal,
    }: Args,
) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("read_page-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let result = async {
        let lock = match personal {
            true => personal_lock(),
            false => device::LOCK.to_owned(),
        };
        let options = nocentraldb::OpenOptions::new(&lock)
            .path(dir.join("reader"))
            .key_file(dir.join("reader.keys"));
        let db = nocentraldb::Db::open(options)
            .await
            .map_err(|e| format!("open: {e}"))?;
        let space = db.spaces().create().await.map_err(|e| e.to_string())?;
        let project = match personal {
            true => Some(
                space
                    .create("projects", [("name", nocentraldb::Value::from("all"))])
                    .await
                    .map_err(|e| e.to_string())?
                    .ids[0],
            ),
            false => None,
        };
        let took = write(&space, items, project).await?;
        println!("wrote {items} objects in {took:?} (personal titles: {personal})");

        let query = db
            .index("tasks", "byPriority")
            .map_err(|e| e.to_string())?
            .take(page);
        for round in 1..=3 {
            let start = Instant::now();
            let found = db.find(&query).await.map_err(|e| e.to_string())?;
            println!(
                "first page, read {round}: {}",
                per_object(start.elapsed(), found.items.len())
            );
        }
        let (start, mut read, mut next) = (Instant::now(), 0, Some(query.clone()));
        while let Some(query) = next.take() {
            let found = db.find(&query).await.map_err(|e| e.to_string())?;
            read += found.items.len();
            next = found.cursor.map(|cursor| query.clone().after(cursor));
        }
        println!("every page:          {}", per_object(start.elapsed(), read));
        Ok(())
    }
    .await;
    let _ = std::fs::remove_dir_all(&dir);
    result
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let Some(args) = parse(std::env::args().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    match run(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("read_page: {e}");
            ExitCode::FAILURE
        }
    }
}
