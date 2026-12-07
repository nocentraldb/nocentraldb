//! A database written before the control-only index (NOC-660) gains it
//! when a relay opens it, and its control entries read as before.

use std::path::PathBuf;

use ncdb_core::change::Kind;
use ncdb_core::ids::SpaceId;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::RelayStore;
use rusqlite::{Connection, params};

/// A temporary directory, removed on drop.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fresh_dir() -> TempDir {
    let mut name = [0u8; 16];
    getrandom::fill(&mut name).expect("a secure generator");
    let name: String = name.iter().map(|b| format!("{b:02x}")).collect();
    let dir = std::env::temp_dir().join(format!("ncdb-relay-controls-{name}"));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    TempDir(dir)
}

/// The `log` table and its index as a relay before NOC-660 wrote them.
const OLD_LOG: &str = "
CREATE TABLE log (
    space BLOB NOT NULL,
    position INTEGER NOT NULL,
    change BLOB NOT NULL,
    accepted_at INTEGER NOT NULL,
    author BLOB NOT NULL,
    kind INTEGER NOT NULL,
    frame BLOB NOT NULL,
    PRIMARY KEY (space, position)
) WITHOUT ROWID;
CREATE UNIQUE INDEX log_change ON log (space, change);
";

#[test]
fn an_older_database_gains_the_control_only_index_when_opened() {
    let dir = fresh_dir();
    let path = dir.0.join("relay.sqlite");
    let space = SpaceId([3; 16]);
    {
        let old = Connection::open(&path).expect("an older database");
        old.execute_batch(OLD_LOG).expect("the older log");
        for position in 1..=30u8 {
            let kind = if position % 10 == 1 {
                Kind::CONTROL
            } else {
                Kind::SEALED
            };
            old.execute(
                "INSERT INTO log VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    space.0,
                    position,
                    [position; 32],
                    1_700_000_000_000i64 + i64::from(position),
                    [9u8; 32],
                    kind.0 as i64,
                    [position; 8]
                ],
            )
            .expect("an older row");
        }
    }

    let store = SqliteStore::open(&path).expect("the relay opens it");

    let index: String = Connection::open(&path)
        .expect("the database")
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'log_controls'",
            [],
            |row| row.get(0),
        )
        .expect("the control-only index exists");
    assert!(index.contains("WHERE kind = 1"), "{index}");
    let read = futures_lite_block_on(store.read_controls_until(space, 0, 30, 64));
    let positions: Vec<u64> = read.iter().map(|entry| entry.position).collect();
    assert_eq!(positions, [1, 11, 21]);
}

fn futures_lite_block_on<T>(
    future: impl std::future::Future<Output = Result<T, ncdb_relay::store::StoreError>>,
) -> T {
    ncdb_relay::conformance::block_on(future).expect("the store reads")
}
