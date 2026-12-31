//! `read_page`: how long a page of an index takes to read, natively, with
//! the Rust SDK (NOC-1099). An example of the SDK, not part of it; it uses
//! only the SDK's public API.
//!
//! ```text
//! cargo run --release --locked -p nocentraldb --example read_page -- [--items <n>] [--page <n>]
//! ```
//!
//! It opens a new database without a relay, writes `items` records of six
//! fields into one space (8,100 by default), and reads them through the
//! index `byPriority`, a page of `page` objects at a time (1,000 by
//! default): three times the first page, then every page to the end. It
//! reports the time of each read and per object read.

#[allow(dead_code)]
#[path = "bulk_import/device.rs"]
mod device;
#[allow(dead_code)]
#[path = "bulk_import/import.rs"]
mod import;

use std::process::ExitCode;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: read_page [--items <n>] [--page <n>]";

fn parse(mut args: impl Iterator<Item = String>) -> Option<(u64, usize)> {
    let (mut items, mut page) = (8_100, 1_000);
    while let Some(arg) = args.next() {
        let value = args.next()?;
        match arg.as_str() {
            "--items" => items = value.parse().ok().filter(|&n| n > 0)?,
            "--page" => page = value.parse().ok().filter(|&n| n > 0)?,
            _ => return None,
        }
    }
    Some((items, page))
}

fn per_object(took: Duration, objects: usize) -> String {
    let ms = took.as_secs_f64() * 1000.0;
    format!(
        "{ms:8.1} ms for {objects:5} objects, {:.3} ms each",
        ms / objects.max(1) as f64
    )
}

async fn run(items: u64, page: usize) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("read_page-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let result = async {
        let db = device::open(&dir, "reader", None, false).await?;
        let space = db.spaces().create().await.map_err(|e| e.to_string())?;
        let written = import::write(&space, items, 100).await?;
        println!("wrote {items} objects in {:?}", written.took);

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
    let Some((items, page)) = parse(std::env::args().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    match run(items, page).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("read_page: {e}");
            ExitCode::FAILURE
        }
    }
}
