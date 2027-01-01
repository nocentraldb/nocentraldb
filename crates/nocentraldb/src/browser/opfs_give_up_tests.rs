//! A browser's store of stored files given up while its calls still run
//! (pm, 2026-12-29, NOC-853): its handles close at once, before its tab
//! reports that it gave the database up, so that the tab taking over opens
//! the files without waiting for a download of the old core to wind down;
//! and an open that waits for a handle another worker holds stops at once.
//! Node has no OPFS, so these run in the `sdk-keys` step of
//! browser-view.yml, in Chromium.

use ncdb_core::file_store::Storage;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::wasm_bindgen_test as test;

use super::fresh;
use super::opfs_files::{free, lock, named, stored_hold};
use crate::stored_file::opfs::Opfs;

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_store_given_up_frees_the_handles_a_running_call_holds() {
    use crate::{Db, FileMeta, OpenOptions};
    let name = fresh("files");
    let db = Db::open(OpenOptions::new(&lock()).browser(&name))
        .await
        .unwrap();
    let space = db.spaces().create().await.unwrap();
    let file = space
        .files()
        .add(std::io::Cursor::new(vec![3u8; 2000]), FileMeta::new(2000))
        .await
        .unwrap();
    let on = format!("{}/{}", space.id(), file.id());
    let opfs = crate::db::lock(&db.inner)
        .files
        .as_ref()
        .and_then(|store| store.storage().on_opfs().cloned())
        .unwrap();
    // A download of this core holds the file, as one waiting on the network
    // does.
    let running = opfs.prepare(std::slice::from_ref(&on)).await.unwrap();
    assert!(!free(&name, &on).await, "the running call holds it");
    crate::stored_file::give_up(&db.inner);
    assert!(free(&name, &on).await, "giving up closed it at once");
    let mut buf = [0; 8];
    assert!(
        opfs.storage().read(&on, 0, &mut buf).is_err(),
        "the running call fails at its next step"
    );
    drop(running);
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_an_open_that_waits_for_another_handle_stops_once_the_store_is_given_up() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let name = named("held");
    let made = opfs.prepare(std::slice::from_ref(&name)).await.unwrap();
    opfs.storage().append(&name, b"x").unwrap();
    opfs.settle(&made).await.unwrap();
    drop(made);
    // Another worker still holds the file, as a tab that just closed may.
    let other = JsFuture::from(stored_hold(&db, &name)).await.unwrap();
    let start = crate::sync::time::Instant::now();
    let (prepared, ()) = tokio::join!(opfs.prepare(std::slice::from_ref(&name)), async {
        crate::sync::time::sleep(std::time::Duration::from_millis(100)).await;
        opfs.close();
    });
    assert!(prepared.is_err(), "a store given up prepares nothing");
    assert!(
        start.elapsed() < std::time::Duration::from_secs(1),
        "it stopped waiting at once: {:?}",
        start.elapsed()
    );
    let _ = js_sys::Reflect::get(&other, &"close".into())
        .ok()
        .and_then(|close| wasm_bindgen::JsCast::dyn_into::<js_sys::Function>(close).ok())
        .map(|close| close.call0(&other));
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_settling_cut_by_giving_up_changes_no_file_after_the_step_that_runs() {
    use super::opfs_files::on_disk;
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let (a, b, b_to, c) = (named("a"), named("b.part"), named("b"), named("c"));
    let mut storage = opfs.storage();
    let made = opfs.prepare(&[a.clone(), b.clone()]).await.unwrap();
    storage.append(&a, b"A").unwrap();
    storage.append(&b, b"B").unwrap();
    opfs.settle(&made).await.unwrap();
    drop(made);

    // One call removes `a`, renames `b` and creates `c`, and the store is
    // given up while its first step runs.
    let call = opfs
        .prepare(&[a.clone(), b.clone(), b_to.clone(), c.clone()])
        .await
        .unwrap();
    storage.remove(&a).unwrap();
    storage.rename(&b, &b_to).unwrap();
    storage.append(&c, b"C").unwrap();
    let (settled, ()) = tokio::join!(opfs.settle(&call), async { opfs.close() });
    assert!(settled.is_err(), "a settling cut short fails");
    drop(call);
    // The step that ran when the store was given up may have ended; none
    // after it changed a file.
    assert_eq!(
        on_disk(&db, &b).await.as_deref(),
        Some(&b"B"[..]),
        "not renamed"
    );
    assert_eq!(on_disk(&db, &b_to).await, None);
    assert_eq!(on_disk(&db, &c).await, None, "not created");
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_copy_whose_store_was_given_up_after_its_name_was_made_writes_nothing() {
    use super::opfs_files::on_disk;
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let (from, copy, to) = (named("m1"), named("m1-copy.adding"), named("m2"));
    let mut storage = opfs.storage();
    let made = opfs.prepare(std::slice::from_ref(&from)).await.unwrap();
    storage.append(&from, b"MOVED").unwrap();
    opfs.settle(&made).await.unwrap();
    drop(made);

    // A move made its copy's name, as it does before the copy, and another
    // tab took the database over before the copy ran.
    let call = opfs
        .prepare(&[from.clone(), copy.clone(), to.clone()])
        .await
        .unwrap();
    opfs.create(&copy).await.unwrap();
    opfs.close();
    assert!(storage.copy(&from, &copy).is_err(), "the copy fails");
    // A given-up store holds no records any more, so its settling does
    // nothing either way.
    let _ = opfs.settle(&call).await;
    drop(call);
    assert_eq!(
        on_disk(&db, &copy).await.as_deref(),
        Some(&[][..]),
        "nothing written into the copy's name"
    );
    assert_eq!(on_disk(&db, &to).await, None, "nothing named");
    assert_eq!(on_disk(&db, &from).await.as_deref(), Some(&b"MOVED"[..]));
}
