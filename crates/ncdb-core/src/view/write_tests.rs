//! Two connections to one file, natively: the transactions `super`
//! begins take the write lock before they read (NOC-892). The browser
//! runs one connection, so these run natively only.

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, as in every test file (NOC-10), although
// these tests are native only.
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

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
    let file =
        File(std::env::temp_dir().join(format!("ncdb-write-{}-{name}.sqlite", std::process::id())));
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
