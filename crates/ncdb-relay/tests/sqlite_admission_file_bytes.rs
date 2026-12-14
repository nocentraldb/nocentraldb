//! A database written before admissions of version 2 (NOC-852) gains the
//! column of their file limit when a relay opens it, and keeps the rows it
//! held: an older admission reads with no limit.

use std::path::PathBuf;

use ncdb_relay::conformance::block_on;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::{Admitted, RelayStore};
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
    let dir = std::env::temp_dir().join(format!("ncdb-relay-admissions-{name}"));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    TempDir(dir)
}

/// The `admissions` table as a relay before NOC-852 wrote it.
const OLD_ADMISSIONS: &str = "
CREATE TABLE admissions (
    identity BLOB PRIMARY KEY,
    until INTEGER NOT NULL,
    spaces INTEGER NOT NULL,
    key BLOB NOT NULL,
    created INTEGER NOT NULL
) WITHOUT ROWID;
";

#[test]
fn an_older_database_gains_the_file_limit_when_opened() {
    let dir = fresh_dir();
    let path = dir.0.join("relay.sqlite");
    let (old, new) = ([0x41; 32], [0x42; 32]);
    {
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(OLD_ADMISSIONS).unwrap();
        connection
            .execute(
                "INSERT INTO admissions VALUES (?1, 100, 2, ?2, 1)",
                params![old, [0x4bu8; 32]],
            )
            .unwrap();
    }
    let store = SqliteStore::open(&path).unwrap();
    let record = block_on(store.admission(old)).unwrap().unwrap();
    assert_eq!((record.spaces, record.created), (2, 1));
    assert_eq!(record.file_bytes, None);

    let admitted = Admitted {
        until: 100,
        spaces: 1,
        key: [0x4b; 32],
        file_bytes: Some(1 << 20),
    };
    block_on(store.admit(new, admitted)).unwrap();
    // A second open finds the column there and changes nothing.
    let again = SqliteStore::open(&path).unwrap();
    let record = block_on(again.admission(new)).unwrap().unwrap();
    assert_eq!(record.file_bytes, Some(1 << 20));
}
