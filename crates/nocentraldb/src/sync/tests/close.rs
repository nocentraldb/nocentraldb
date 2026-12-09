//! Dropping the last handle of a database that syncs closes it before the
//! drop returns (NOC-889): the sync thread stops, and the SQLite file is
//! closed, so a reopen of the same directory at once finds it free. A
//! database whose sync thread still held it after the drop failed the
//! reopen's first write with "database is locked".

use super::reopen::open_at;
use super::support::*;
use crate::db::DATABASE_FILE;
use crate::value::Value;

/// How many times the test drops and reopens the database.
const ROUNDS: usize = 20;

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_database_is_closed_when_the_drop_returns() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let wal = dir.0.join("data").join(format!("{DATABASE_FILE}-wal"));
    for round in 0..ROUNDS {
        let db = open_at(&dir, &relay.url()).await;
        let space = db.spaces().create().await.expect("a space");
        space
            .write(|tx| {
                tx.create("tasks", [("title", Value::from("written, then dropped"))])?;
                Ok(())
            })
            .await
            .unwrap_or_else(|error| panic!("round {round}: the write failed: {error}"));
        // The sync thread is busy pushing the write when the app drops
        // the database.
        drop((space, db));
        // The last connection to close removes the write-ahead log.
        assert!(
            !wal.exists(),
            "round {round}: the database is still open after its drop"
        );
    }
}
