//! `ncdb-relay end-restore --database <path>`: ends a restore of the
//! self-hosted relay (RFC 0007, "Restores and the relay epoch"; NOC-890,
//! named on NOC-1006). Run it while the server is stopped, on the restored
//! database: it re-applies every accepted shred in the restored log, then
//! draws a new relay epoch, and prints one line:
//!
//! ```text
//! end-restore: done, epoch <32 hex digits>, <n> spaces checked, <m> person-key records deleted
//! ```
//!
//! It runs to the end in one go, as nothing bounds its time here. It
//! refuses a path that holds no database, so a mistyped path does not end
//! a restore on a new, empty one. Running it again does no harm, and draws
//! another epoch.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::{EndRestore, Relay};
use ncdb_relay_server::config;

/// The subcommand's name, the first argument.
pub const COMMAND: &str = "end-restore";

const USAGE: &str = "usage: ncdb-relay end-restore --database <path>";

/// Runs the subcommand on the arguments after its name.
pub async fn main(args: impl Iterator<Item = String>) -> ExitCode {
    let Some(database) = parse(args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(&database).await {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("ncdb-relay end-restore: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The database path of `--database <path>`, the only arguments it takes.
fn parse(mut args: impl Iterator<Item = String>) -> Option<PathBuf> {
    let (flag, path) = (args.next()?, args.next()?);
    (flag == "--database" && args.next().is_none()).then(|| PathBuf::from(path))
}

async fn run(database: &Path) -> Result<String, String> {
    if !database.is_file() {
        return Err(format!("{}: no database there", database.display()));
    }
    let store = SqliteStore::open(database).map_err(|e| e.to_string())?;
    let relay = Relay::new(store, config(BTreeSet::new()));
    match relay.end_restore(None, || true).await {
        Ok(EndRestore::Done {
            epoch,
            spaces,
            deleted,
        }) => {
            let epoch: String = epoch.0.iter().map(|b| format!("{b:02x}")).collect();
            Ok(format!(
                "end-restore: done, epoch {epoch}, {spaces} spaces checked, \
                 {deleted} person-key records deleted"
            ))
        }
        // It is never asked to stop, so it does not pause.
        Ok(EndRestore::Paused { .. }) => Err("the run stopped before the end".to_owned()),
        Err(code) => Err(format!(
            "the database failed: {code:?}; nothing more was done"
        )),
    }
}
