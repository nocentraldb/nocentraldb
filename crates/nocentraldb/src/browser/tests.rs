//! The database on OPFS in a dedicated worker (NOC-175; RFC 0006, "The
//! browser", as the owner decided NOC-231): its name, its place on OPFS,
//! its keys and how durable it is. The name checks and the refusal outside
//! a worker run in Node, in the gates; Node has neither OPFS nor a worker,
//! so the rest is ignored there, and the `sdk-keys` step of
//! browser-view.yml runs it in Chromium.

use std::path::Path;

use ncdb_core::model_lock::ModelLock;
use ncdb_core::view::View;
use ncdb_core::view::browser::{InstallError, Storage as Vfs, exists, install};
use wasm_bindgen_test::wasm_bindgen_test as test;

use super::{Placed, delete, named, other_of, place, release, valid_name};
use crate::durability::Storage;
use crate::error::ErrorCode;
use crate::keys::Keys;

const LOCK: &str = include_str!("../../tests/model/model.lock.json");

/// A database name no other test uses.
pub(super) fn fresh(what: &str) -> String {
    let random = crate::keys::random();
    let tag: String = random[..6].iter().map(|b| format!("{b:02x}")).collect();
    format!("{what}-{tag}")
}

/// Whether `a` and `b` are the same keys.
fn same(a: &Keys, b: &Keys) -> bool {
    *a.encode() == *b.encode()
}

/// Opens the view at the place's path and drops it, as a first open does.
fn open_view(placed: &Placed) {
    let lock = ModelLock::from_json(LOCK).unwrap();
    drop(View::open(Path::new(&placed.path), &lock).unwrap());
}

#[test]
fn another_open_database_is_read_from_its_workers_lock_name() {
    // The worker of each open database holds `nocentraldb/<name>/worker`;
    // the page's own lock, this database's own worker and locks of other
    // kinds name no other database (NOC-1032).
    let held = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        other_of(
            "account",
            held(&["nocentraldb/account/worker", "nocentraldb/board/worker"])
        ),
        Some("board".to_owned())
    );
    assert_eq!(
        other_of(
            "account",
            held(&[
                "nocentraldb/account/worker",
                "nocentraldb/board",
                "app/board/worker"
            ])
        ),
        None
    );
    assert_eq!(other_of("account", held(&["nocentraldb/../worker"])), None);
}

#[test]
fn only_a_handle_another_worker_holds_names_the_open_database() {
    let acquire = "acquire sync access handle";
    let other = || Some("board".to_owned());
    // The handle is taken, and the lock of "board" is held: name it.
    let taken = named(
        InstallError::refused_by_browser(acquire, "NoModificationAllowedError", "taken"),
        other(),
    );
    assert_eq!(taken.code(), ErrorCode::StorageFailed);
    assert!(
        taken
            .to_string()
            .contains("the database \"board\" of this origin is open")
    );
    // Another refusal, such as a full quota, keeps the browser's reason,
    // though "board" is open beside it (NOC-1032).
    let full = named(
        InstallError::refused_by_browser(acquire, "QuotaExceededError", "the quota is full"),
        other(),
    );
    assert_eq!(full.code(), ErrorCode::StorageFailed);
    assert!(!full.to_string().contains("board"), "{}", full.to_string());
    assert!(
        full.to_string()
            .contains("QuotaExceededError: the quota is full")
    );
    // A taken handle with no other database's lock names both causes.
    let unknown = named(
        InstallError::refused_by_browser(acquire, "NoModificationAllowedError", "taken"),
        None,
    );
    assert!(unknown.to_string().contains("if another tab holds it"));
}

#[test]
fn a_name_is_1_to_64_characters_of_lowercase_letters_digits_dash_and_underscore() {
    let longest = "a".repeat(64);
    for name in ["default", "a", "my-db_2", "0", longest.as_str()] {
        assert!(valid_name(name).is_ok(), "{name:?} is refused");
    }
    let too_long = "a".repeat(65);
    for name in ["", too_long.as_str(), "A", "a/b", "..", "a b", "ü", "a.b"] {
        let refused = valid_name(name).expect_err(name);
        assert_eq!(refused.code(), ErrorCode::InvalidValue, "{name:?}");
    }
}

#[test]
async fn a_database_at_a_name_is_refused_outside_a_dedicated_worker() {
    // Node is no dedicated worker: OPFS's synchronous handles exist only there.
    let worker = js_sys::Reflect::has(&js_sys::global(), &"DedicatedWorkerGlobalScope".into());
    if worker.unwrap_or(false) {
        return;
    }
    let refused = place("default", Keys::generate)
        .await
        .err()
        .expect("refused");
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
}

#[test]
async fn a_name_that_is_not_allowed_is_refused_before_anything_opens() {
    let refused = place("Not/Allowed", Keys::generate)
        .await
        .err()
        .expect("refused");
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_database_file_exists_once_a_view_was_opened_there() {
    assert_eq!(install().await.unwrap(), Vfs::Opfs);
    let path = format!("/{}/nocentraldb.sqlite", fresh("exists"));
    assert!(!exists(&path).await.unwrap());

    let lock = ModelLock::from_json(LOCK).unwrap();
    drop(View::open(Path::new(&path), &lock).unwrap());

    assert!(exists(&path).await.unwrap());
    assert!(
        !exists(&format!("/{}/nocentraldb.sqlite", fresh("never")))
            .await
            .unwrap()
    );
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_database_lives_at_its_name_and_keeps_its_keys_across_opens() {
    let name = fresh("reopen");

    let first = place(&name, Keys::generate).await.unwrap();
    assert_eq!(first.path, format!("/{name}/nocentraldb.sqlite"));
    open_view(&first);
    let second = place(&name, Keys::generate).await.unwrap();

    assert!(same(&first.keys, &second.keys));
    assert_eq!(second.path, first.path);
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_copy_on_opfs_without_persistent_storage_is_best_effort() {
    // Playwright's Chromium does not grant persistent storage (NOC-33).
    let placed = place(&fresh("durable"), Keys::generate).await.unwrap();

    assert_eq!(placed.storage, Storage::BestEffort);
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_two_names_are_two_databases_with_their_own_keys() {
    let one = place(&fresh("one"), Keys::generate).await.unwrap();
    let two = place(&fresh("two"), Keys::generate).await.unwrap();

    assert_ne!(one.path, two.path);
    assert!(!same(&one.keys, &two.keys));
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_database_whose_keys_are_gone_does_not_open_and_draws_none() {
    let name = fresh("keyless");
    let placed = place(&name, Keys::generate).await.unwrap();
    open_view(&placed);
    let keys = crate::keys::browser::indexeddb::IndexedDb::open(&name)
        .await
        .unwrap();
    keys.delete("key-record").await.unwrap();
    keys.delete("wrapping-key").await.unwrap();
    drop(keys);

    let refused = place(&name, Keys::generate).await.err().expect("refused");

    assert_eq!(refused.code(), ErrorCode::StorageFailed);
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_each_database_reserves_its_two_slots_in_the_pool() {
    // The pool starts with six slots; four databases with their journals
    // need eight.
    for n in 0..4 {
        let placed = place(&fresh(&format!("slots{n}")), Keys::generate)
            .await
            .unwrap();
        open_view(&placed);
    }
}

#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
export async function poolIsFree() {
    const files = async (dir) => {
        const all = [];
        for await (const handle of dir.values()) {
            if (handle.kind === "file") all.push(handle);
            else all.push(...(await files(handle)));
        }
        return all;
    };
    const root = await navigator.storage.getDirectory();
    const pool = await root.getDirectoryHandle(".opfs-sahpool");
    for (const file of await files(pool)) {
        try {
            (await file.createSyncAccessHandle()).close();
        } catch {
            return false;
        }
    }
    return true;
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = poolIsFree)]
    fn pool_is_free_js() -> js_sys::Promise;
}

/// Whether this worker can take every file of the pool with a sync access
/// handle, as another tab's worker would: whether no pool holds them.
async fn pool_is_free() -> bool {
    wasm_bindgen_futures::JsFuture::from(pool_is_free_js())
        .await
        .unwrap()
        .as_bool()
        .unwrap()
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_release_gives_the_pools_handles_back_and_the_next_open_takes_them_again() {
    // NOC-352: the next tab's worker can open the database while this
    // worker still exists.
    let placed = place(&fresh("release"), Keys::generate).await.unwrap();
    open_view(&placed);
    assert!(
        !pool_is_free().await,
        "the open pool lets its files be taken"
    );

    assert!(release(), "the pool kept its handles");
    assert!(pool_is_free().await, "a file of the pool is still held");

    let again = place(&placed.name, Keys::generate).await.unwrap();
    assert!(!again.drawn, "the database was not found again");
    open_view(&again);
}

const DB_LOCK: &str = LOCK;

#[test]
fn a_browser_name_together_with_another_place_is_refused() {
    use crate::{Db, OpenOptions};
    let both = OpenOptions::new(DB_LOCK).browser("default").in_memory();
    let Err(refused) = now_ready(Db::open(both)) else {
        panic!("a browser name together with in_memory() opened");
    };
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
}

#[test]
fn a_browser_delete_with_a_key_file_is_refused() {
    use crate::{DeleteDatabase, delete_browser_database_with};
    let options = DeleteDatabase {
        key_file: Some("keys".into()),
        ..DeleteDatabase::default()
    };
    let Err(refused) = now_ready(delete_browser_database_with("default", options)) else {
        panic!("a browser delete with a key file went ahead");
    };
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
}

/// The result of a future that does not wait, as an open refused before
/// anything opens.
fn now_ready<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("the open waited"),
    }
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_database_opened_at_a_name_keeps_its_data_and_its_member_across_opens() {
    use crate::{Db, OpenOptions, Value};
    let name = fresh("db");
    let db = Db::open(OpenOptions::new(DB_LOCK).browser(&name))
        .await
        .unwrap();
    let member = db.invitation().await.to_string();
    let project = db.spaces().create().await.unwrap();
    let written = project
        .write(|tx| {
            tx.create("tasks", [("title", Value::from("on OPFS"))])?;
            Ok(())
        })
        .await
        .unwrap();
    let report = db.durability();
    assert_eq!(report.storage, Storage::BestEffort);
    assert!(report.unconfirmed > 0 && report.at_risk);
    assert!(report.oldest_unconfirmed_at.is_some());
    let space = project.id();
    drop(project);
    drop(db);

    let db = Db::open(OpenOptions::new(DB_LOCK).browser(&name))
        .await
        .unwrap();

    assert_eq!(db.invitation().await.to_string(), member);
    let project = db.spaces().get(space).await.unwrap();
    assert!(
        project
            .get("tasks", written.ids[0])
            .await
            .unwrap()
            .is_some()
    );
}

/// A recovery code recovers onto a browser database that waits to be
/// paired, under its name: the member key drawn for the pairing is dropped
/// and IndexedDB keeps the recovered keys (NOC-710).
#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_database_waiting_to_be_paired_recovers_the_account_under_its_name() {
    use crate::{AccountOrigin, Db, OpenOptions};
    let laptop = Db::open(OpenOptions::new(DB_LOCK).in_memory())
        .await
        .unwrap();
    let words = laptop
        .account()
        .recovery_code()
        .await
        .unwrap()
        .expect("a new account has its code")
        .words()
        .join(" ");
    let name = fresh("waiting");
    let waiting = Db::open(OpenOptions::new(DB_LOCK).browser(&name).pairing())
        .await
        .unwrap();
    let drawn = waiting.member();
    drop(waiting);

    let phone = Db::open(OpenOptions::new(DB_LOCK).browser(&name).recover(&words))
        .await
        .unwrap();

    assert_eq!(phone.account().origin(), Some(AccountOrigin::Recovered));
    assert_eq!(phone.account().identity(), laptop.account().identity());
    assert_ne!(phone.member(), drawn);
    let member = phone.member();
    drop(phone);
    let phone = Db::open(OpenOptions::new(DB_LOCK).browser(&name))
        .await
        .unwrap();
    assert_eq!(phone.member(), member);
    assert_eq!(phone.account().origin(), Some(AccountOrigin::Recovered));
}

/// Syncing from the browser, under this module so the harness's filter
/// `browser::tests::` runs it.
#[path = "sync_tests.rs"]
mod sync;

/// A relay function that gives no URL in time, on the browser's event
/// loop (NOC-585).
#[path = "relay_bound_tests.rs"]
mod relay_bound;

/// Deleting a closed database (NOC-531).
#[path = "delete_tests.rs"]
mod delete_tests;

/// Pairing with one scan through the relay with a native device (NOC-993).
#[path = "pairing_tests.rs"]
mod pairing;

/// Stored files on OPFS (NOC-853).
#[path = "opfs_files_tests.rs"]
mod opfs_files;

/// Calls that settle side by side on OPFS (NOC-853).
#[path = "opfs_settle_tests.rs"]
mod opfs_settle;

/// A store of stored files given up while its calls still run (NOC-853).
#[path = "opfs_give_up_tests.rs"]
mod opfs_give_up;

/// A file that cannot be created, and a call dropped while it opens a
/// file (NOC-853).
#[path = "opfs_cut_tests.rs"]
mod opfs_cut;
