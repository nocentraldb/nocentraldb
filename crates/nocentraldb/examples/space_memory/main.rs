//! `space_memory`: what one open space of small changes keeps in memory
//! (NOC-691), natively, with the Rust SDK. An example of the SDK, not part
//! of it; it uses only the SDK's public API.
//!
//! ```text
//! cargo build --release --locked -p ncdb-relay-server --bin ncdb-relay
//! cargo run --release --locked -p nocentraldb --example space_memory -- \
//!   [--changes <n>] [--more <n>] [--relay-bin <path>]
//! ```
//!
//! A first process writes `n` records of the bulk import measurement into
//! a new space, one record to a change, online, and waits until the relay
//! holds them. It then starts itself again as a process of its own,
//! `space_memory measure <dir> <relay> <space> <more>`, so that what it
//! reports is that device's memory and not the writer's. That process
//! opens the database without a relay and reads the space (after open),
//! opens it again syncing with the relay and waits until the device and
//! the relay agree (after a first sync), and writes `more` records, one to
//! a change, until the relay holds them (after the writes). After each
//! step it reports the bytes on Rust's heap, which SQLite's own memory
//! comes on top of, and the process's resident memory now and at its peak.
//! It also reports how many changes a second the device wrote: over the
//! first and the last thousand of the `n`, and over the `more` (NOC-824).

// It shares the modules of bulk_import, and uses only part of each.
#[allow(dead_code)]
#[path = "../bulk_import/device.rs"]
mod device;
#[allow(dead_code)]
#[path = "../bulk_import/import.rs"]
mod import;
#[allow(dead_code)]
#[path = "../bulk_import/memory.rs"]
mod memory;
#[allow(dead_code)]
#[path = "../bulk_import/relay.rs"]
mod relay;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::str::FromStr;
use std::time::Instant;

use nocentraldb::SpaceId;

#[global_allocator]
static COUNTING: memory::Counting = memory::Counting;

const USAGE: &str = "usage: space_memory [--changes <n>] [--more <n>] [--relay-bin <path>]";

/// What the command line asks for.
struct Args {
    changes: u64,
    more: u64,
    relay_bin: Option<PathBuf>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Option<Args> {
    let mut parsed = Args {
        changes: 81_000,
        more: 1_000,
        relay_bin: None,
    };
    while let Some(arg) = args.next() {
        let value = args.next()?;
        match arg.as_str() {
            "--changes" => parsed.changes = value.parse().ok().filter(|&n| n > 0)?,
            "--more" => parsed.more = value.parse().ok()?,
            "--relay-bin" => parsed.relay_bin = Some(PathBuf::from(value)),
            _ => return None,
        }
    }
    Some(parsed)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let mut args = std::env::args().skip(1).peekable();
    let result = if args.peek().map(String::as_str) == Some("measure") {
        args.next();
        match (args.next(), args.next(), args.next(), args.next()) {
            (Some(dir), Some(relay), Some(space), Some(more)) => {
                measure(Path::new(&dir), &relay, &space, &more).await
            }
            _ => Err(USAGE.to_owned()),
        }
    } else {
        match parse(args) {
            Some(args) => fill(args).await,
            None => Err(USAGE.to_owned()),
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("space_memory: {error}");
            ExitCode::FAILURE
        }
    }
}

/// A directory of its own for one run, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<TempDir, String> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("space-memory-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(TempDir(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes the space, then measures it in a process of its own.
async fn fill(args: Args) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // target/<profile>/examples/space_memory → target/<profile>/ncdb-relay
    let relay_bin = match args.relay_bin {
        Some(path) => path,
        None => exe
            .parent()
            .and_then(Path::parent)
            .ok_or("no target directory")?
            .join(format!("ncdb-relay{}", std::env::consts::EXE_SUFFIX)),
    };
    let dir = TempDir::new()?;
    let invitation = device::open(&dir.0, "laptop", None, false)
        .await?
        .invitation()
        .await
        .to_string();
    let relay = relay::Relay::start(&relay_bin, &dir.0, &invitation)?;
    let start = Instant::now();
    let (space, (first, last)) = {
        let laptop = device::open(&dir.0, "laptop", Some(&relay.url), false).await?;
        let space = laptop.spaces().create().await.map_err(|e| e.to_string())?;
        let rates = write_timed(&space, args.changes).await?;
        device::synced(&laptop).await?;
        (space.id(), rates)
    };
    println!("native, {} changes of one record each", args.changes);
    println!(
        "written and held by the relay in {:.0} s",
        start.elapsed().as_secs_f64()
    );
    println!("writes a second, the first {first}");
    println!("writes a second, the last {last}");
    // The writer's database is closed: the measuring device opens it.
    let status = Command::new(&exe)
        .arg("measure")
        .arg(&dir.0)
        .args([
            relay.url.as_str(),
            &space.to_string(),
            &args.more.to_string(),
        ])
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("the measuring process ended with {status}"));
    }
    Ok(())
}

/// The changes timed at the start and at the end of a write run.
const WINDOW: u64 = 1_000;

/// The rate of `n` writes over `written`, as "<n>: <rate>/s".
fn rate(n: u64, written: &import::Written) -> String {
    format!("{n}: {:.1}/s", n as f64 / written.took.as_secs_f64())
}

/// Writes `changes` records, one to a change, and gives the write rate
/// over the first and the last `WINDOW` of them.
async fn write_timed(space: &nocentraldb::Space, changes: u64) -> Result<(String, String), String> {
    let head = WINDOW.min(changes);
    let tail = WINDOW.min(changes - head);
    let first = rate(head, &import::write(space, head, 1).await?);
    if changes - head - tail > 0 {
        import::write(space, changes - head - tail, 1).await?;
    }
    let last = match tail {
        0 => first.clone(),
        _ => rate(tail, &import::write(space, tail, 1).await?),
    };
    Ok((first, last))
}

/// The resident memory of this process now and at its peak, in bytes.
fn resident() -> (u64, u64) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let field = |name: &str| {
        status
            .lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|kib| kib.parse::<u64>().ok())
            .map_or(0, |kib| kib * 1024)
    };
    (field("VmRSS:"), field("VmHWM:"))
}

fn report(step: &str, base: u64) {
    let mb = |bytes: u64| format!("{:.1} MB", bytes as f64 / 1_000_000.0);
    let (now, peak) = resident();
    println!(
        "{step:<22} heap {:>9}   resident {:>9}   peak resident {:>9}",
        mb(memory::heap().saturating_sub(base)),
        mb(now),
        mb(peak)
    );
}

/// The measuring device: open, first sync, more writes.
async fn measure(dir: &Path, relay: &str, space: &str, more: &str) -> Result<(), String> {
    let space = SpaceId::from_str(space).map_err(|e| format!("{e}"))?;
    let more: u64 = more.parse().map_err(|_| USAGE.to_owned())?;
    let base = memory::heap();
    report("before open", base);
    {
        let offline = device::open(dir, "laptop", None, false).await?;
        let on = offline
            .spaces()
            .get(space)
            .await
            .map_err(|e| e.to_string())?;
        report("after open", base);
        drop((on, offline));
    }
    let laptop = device::open(dir, "laptop", Some(relay), false).await?;
    let on = laptop
        .spaces()
        .get(space)
        .await
        .map_err(|e| e.to_string())?;
    device::synced(&laptop).await?;
    report("after a first sync", base);
    if more > 0 {
        let each = write_each(&on, more).await?;
        device::synced(&laptop).await?;
        report(&format!("after {more} more writes"), base);
        let took: f64 = each.iter().map(|d| d.as_secs_f64()).sum();
        println!("writes a second, the {more}: {:.1}/s", more as f64 / took);
        print_windows(&each);
    }
    Ok(())
}

/// The writes after open timed in windows (NOC-855): the first write on
/// its own, then the rate over each `STEP` writes.
const STEP: usize = 100;

/// Writes `more` records, one to a change, and gives how long each took.
async fn write_each(
    space: &nocentraldb::Space,
    more: u64,
) -> Result<Vec<std::time::Duration>, String> {
    let mut each = Vec::with_capacity(more as usize);
    for i in 0..more {
        let start = Instant::now();
        space
            .write(|tx| {
                tx.create("tasks", import::fields(i))?;
                Ok(())
            })
            .await
            .map_err(|e| format!("write {i}: {e}"))?;
        each.push(start.elapsed());
    }
    Ok(each)
}

fn print_windows(each: &[std::time::Duration]) {
    let Some(first) = each.first() else { return };
    println!(
        "the first write after open took {:.0} ms",
        first.as_secs_f64() * 1000.0
    );
    for (n, window) in each[1..].chunks(STEP).enumerate() {
        let took: f64 = window.iter().map(|d| d.as_secs_f64()).sum();
        let slowest = window
            .iter()
            .max()
            .map_or(0.0, |d| d.as_secs_f64() * 1000.0);
        println!(
            "  writes {:>4}..{:<4} {:>7.1}/s   slowest {slowest:.1} ms",
            1 + n * STEP,
            1 + n * STEP + window.len(),
            window.len() as f64 / took
        );
    }
}
