//! Where every write transaction of the view begins, and how the view's
//! connection is set up.

use rusqlite::{Connection, Savepoint, Transaction};

/// Sets up `conn` for the view: WAL mode, `synchronous = FULL` and
/// `secure_delete` on (RFC 0006, "Desktop and mobile" and "What the view
/// stores in plaintext").
pub(super) fn prepare(conn: &Connection) -> rusqlite::Result<()> {
    // journal_mode answers with the mode it set, so it is a query.
    conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
    conn.execute_batch("PRAGMA synchronous = FULL; PRAGMA secure_delete = ON;")?;
    // A checkpoint folds the write-ahead log back at about 4 MiB (1,000
    // pages); after one, the file shrinks to that size again, instead of
    // keeping the size a burst grew it to until the database closes
    // (NOC-422). Where a browser keeps a rollback journal, it does not
    // apply.
    conn.execute_batch("PRAGMA journal_size_limit = 4194304;")
}

/// Begins a write transaction on `conn`; inside one already, a savepoint
/// of it, which rolls back alone.
pub(super) fn begin(conn: &mut Connection) -> rusqlite::Result<Savepoint<'_>> {
    conn.savepoint()
}

/// Begins the write transaction of a batch on `conn`, which
/// [`View::end_batch`](super::View::end_batch) commits.
pub(super) fn begin_batch(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("BEGIN")
}

/// Begins the write transaction an open runs in, on `conn`, which the open
/// keeps after.
pub(super) fn begin_open(conn: &Connection) -> rusqlite::Result<Transaction<'_>> {
    conn.unchecked_transaction()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    /// A file for the test's database, removed with its journals.
    struct File(PathBuf);

    impl Drop for File {
        fn drop(&mut self) {
            for suffix in ["", "-wal", "-shm"] {
                let mut path = self.0.clone().into_os_string();
                path.push(suffix);
                let _ = std::fs::remove_file(path);
            }
        }
    }

    fn connect(file: &File) -> Connection {
        let conn = Connection::open(&file.0).unwrap();
        prepare(&conn).unwrap();
        conn
    }

    fn count(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))
            .unwrap()
    }

    /// Runs `write` on a connection to a new database with a table `t`:
    /// it begins a write transaction, reads `t`, calls `between`, which has
    /// another connection insert into `t` meanwhile, then inserts into `t`
    /// and commits. Checks that both inserts commit.
    fn read_then_write(
        name: &str,
        write: impl FnOnce(&mut Connection, &dyn Fn()) -> rusqlite::Result<()>,
    ) {
        let file = File(
            std::env::temp_dir().join(format!("ncdb-write-{}-{name}.sqlite", std::process::id())),
        );
        let mut first = connect(&file);
        first.execute_batch("CREATE TABLE t (x)").unwrap();
        let second = std::sync::Mutex::new(Some(connect(&file)));
        let other = std::sync::Mutex::new(None);
        let between = || {
            let second = second.lock().unwrap().take().expect("called once");
            let (began, ready) = mpsc::channel();
            *other.lock().unwrap() = Some(std::thread::spawn(move || {
                began.send(()).unwrap();
                second.execute("INSERT INTO t VALUES (2)", []).map(|_| ())
            }));
            ready.recv().unwrap();
            // The other connection tries to write meanwhile.
            std::thread::sleep(Duration::from_millis(100));
        };

        let written = write(&mut first, &between);

        let other = other.lock().unwrap().take().expect("between ran");
        let other = other.join().unwrap();
        written.expect("the first write commits");
        other.expect("the other write commits after the first");
        assert_eq!(count(&first), 2);
    }

    /// A write transaction that reads, then writes, while another
    /// connection commits a write in between (NOC-892): begun DEFERRED,
    /// its write failed at once with "database is locked", since it read
    /// a snapshot the other's commit made stale, and no wait helps then.
    #[test]
    fn a_write_that_read_first_is_not_failed_by_a_commit_in_between() {
        read_then_write("write", |conn, between| {
            let tx = begin(conn)?;
            assert_eq!(count(&tx), 0);
            between();
            tx.execute("INSERT INTO t VALUES (1)", [])?;
            tx.commit()
        });
    }

    /// The same for a batch's transaction (NOC-755).
    #[test]
    fn a_batch_that_read_first_is_not_failed_by_a_commit_in_between() {
        read_then_write("batch", |conn, between| {
            begin_batch(conn)?;
            assert_eq!(count(conn), 0);
            between();
            conn.execute("INSERT INTO t VALUES (1)", [])?;
            conn.execute_batch("COMMIT")
        });
    }

    /// The same for the transaction an open runs in.
    #[test]
    fn an_open_that_read_first_is_not_failed_by_a_commit_in_between() {
        read_then_write("open", |conn, between| {
            let tx = begin_open(conn)?;
            assert_eq!(count(&tx), 0);
            between();
            tx.execute("INSERT INTO t VALUES (1)", [])?;
            tx.commit()
        });
    }
}
