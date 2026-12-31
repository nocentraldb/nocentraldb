//! What a read costs that does not depend on the clock (NOC-1099): reading
//! objects derives no member key per object or per field. Each derivation
//! is an elliptic-curve multiplication; one for each field of the model
//! made a page of 1,000 objects three to four times slower to read.

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so these tests run on both targets.
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use crate::keys::DERIVED;
use crate::space::Space;
use crate::value::Value;
use crate::{Db, OpenOptions};

const LOCK: &str = include_str!("../tests/model/model.lock.json");

/// Polls `future`, which must not wait.
fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("an SDK call waited"),
    }
}

/// A database in memory with one space of `n` tasks, each with six fields.
fn tasks(n: i64) -> (Db, Space) {
    let db = now(Db::open(OpenOptions::new(LOCK).in_memory())).unwrap();
    let space = now(db.spaces().create()).unwrap();
    now(space.write(|tx| {
        for i in 0..n {
            tx.create(
                "tasks",
                [
                    ("title", Value::from(format!("task {i}"))),
                    ("status", Value::from("open")),
                    ("priority", Value::from(i % 5)),
                    ("estimate", Value::from(0.5)),
                    ("urgent", Value::from(i % 2 == 0)),
                    ("tags", Value::add(["one", "two"])),
                ],
            )?;
        }
        Ok(())
    }))
    .unwrap();
    (db, space)
}

/// The derivations of member keys that `read` makes, and what it read.
fn derivations<T>(read: impl FnOnce() -> T) -> (u64, T) {
    let before = DERIVED.with(std::cell::Cell::get);
    let read = read();
    (DERIVED.with(std::cell::Cell::get) - before, read)
}

#[test]
fn a_page_of_an_index_derives_no_member_key_per_object() {
    let (db, _space) = tasks(300);
    let page = |take: usize| {
        let query = db.index("tasks", "byPriority").unwrap().take(take);
        derivations(|| now(db.find(&query)).unwrap().items.len())
    };
    let (small, read) = page(10);
    assert_eq!(read, 10);
    let (large, read) = page(300);
    assert_eq!(read, 300);
    assert_eq!(
        large, small,
        "a page of 300 objects derived {large} member keys, one of 10 {small}"
    );
}

#[test]
fn a_page_of_an_index_loads_each_object_once() {
    let (db, _space) = tasks(300);
    let query = db.index("tasks", "byPriority").unwrap().take(300);
    let before = crate::personal::ROWS_LOADED.with(std::cell::Cell::get);
    let read = now(db.find(&query)).unwrap().items.len();
    let loaded = crate::personal::ROWS_LOADED.with(std::cell::Cell::get) - before;
    assert_eq!(read, 300);
    assert_eq!(loaded, 300, "a page of 300 objects loaded {loaded} rows");
}
