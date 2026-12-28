//! NOC-1060 cross-version reproduction, half two, at v0.6.0-beta.5 with
//! the diagnostic: the device and relay files that v0.5.0-beta.1 left in
//! `NOC1060_OUT` (see xv05 there), opened again and synced through the
//! Lambda harness. The stderr lines name every session end.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use super::island_reopen_model as model;
use super::relay_support::TempDir;
use super::support::*;
use crate::db::{Db, OpenOptions};

#[tokio::test(flavor = "multi_thread")]
async fn noc_1060_open_the_0_5_files_on_0_6() {
    let out = std::path::PathBuf::from(std::env::var("NOC1060_OUT").expect("NOC1060_OUT"));
    let device = out.join("device");
    let relay_dir = TempDir(out.join("relay"));
    let allowed = BTreeSet::from([account().verifying_key().to_bytes()]);
    let addr = serve_on(&relay_dir, allowed, None, true).await;
    let options = OpenOptions::new(&model())
        .path(device.join("data"))
        .key_file(device.join("member.key"))
        .relay(&format!("ws://{addr}"));
    let db: Db = Db::open(options).await.expect("the lock opens");
    eprintln!("0.6 opened: {:?}", db.sync().current());
    let started = Instant::now();
    let mut last = db.sync().current();
    while started.elapsed() < Duration::from_secs(60) {
        let status = db.sync().current();
        if status.connection != last.connection || status.unconfirmed / 500 != last.unconfirmed / 500 {
            eprintln!("{:>6} ms {:?}", started.elapsed().as_millis(), status);
        }
        last = status;
        if last.unconfirmed == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    eprintln!("0.6 end: {last:?}");
    std::mem::forget(relay_dir);
}
