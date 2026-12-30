//! Calls that settle side by side on a browser's store of stored files
//! (pm, 2026-12-29, NOC-853): calls settle one at a time, each learns the
//! outcome of its own renames, a call cut off before it settled leaves
//! them to the next one, and a failure reaches only the calls that hold
//! the file. Node has no OPFS, so these run in the `sdk-keys` step of
//! browser-view.yml, in Chromium.

use ncdb_core::file_store::Storage;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::wasm_bindgen_test as test;

use super::fresh;
use super::opfs_files::{free, named, on_disk, stored_remove, stored_write};
use crate::stored_file::opfs::Opfs;

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_two_calls_that_settle_at_once_each_learn_the_outcome_of_their_own_renames() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let (a_from, a_to) = (named("a.adding"), named("a"));
    let (b_from, b_to) = (named("b.adding"), named("b"));
    let mut storage = opfs.storage();
    let made = opfs
        .prepare(&[a_from.clone(), b_from.clone()])
        .await
        .unwrap();
    storage.append(&a_from, b"a").unwrap();
    storage.append(&b_from, b"b").unwrap();
    opfs.settle(&made).await.unwrap();
    drop(made);

    // Two adds whose calls run side by side, as `spawn_local` runs them.
    let a = opfs.prepare(&[a_from.clone(), a_to.clone()]).await.unwrap();
    let b = opfs.prepare(&[b_from.clone(), b_to.clone()]).await.unwrap();
    storage.rename(&a_from, &a_to).unwrap();
    storage.rename(&b_from, &b_to).unwrap();
    // A's file goes from OPFS behind the store's back, so its move fails.
    JsFuture::from(stored_remove(&db, &a_from)).await.unwrap();
    let (settled_b, settled_a) = tokio::join!(opfs.settle(&b), opfs.settle(&a));
    assert!(
        settled_b.is_ok(),
        "B's own move went through: {settled_b:?}"
    );
    assert!(settled_a.is_err(), "A learns that its move failed");
    let mut buf = [0; 1];
    assert_eq!(
        storage.read(&b_to, 0, &mut buf).unwrap(),
        1,
        "B reads its file"
    );
    drop((a, b));
    assert_eq!(on_disk(&db, &b_to).await.as_deref(), Some(&b"b"[..]));
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_rename_whose_call_ended_before_it_settled_is_done_by_the_next_call() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let (part, file, other) = (named("x.part"), named("x"), named("y"));
    let mut storage = opfs.storage();
    let made = opfs.prepare(std::slice::from_ref(&part)).await.unwrap();
    storage.append(&part, b"sealed").unwrap();
    opfs.settle(&made).await.unwrap();
    drop(made);

    // A call cut off between its rename and its settling, as a dropped
    // future or an early return is.
    let cut = opfs.prepare(&[part.clone(), file.clone()]).await.unwrap();
    storage.rename(&part, &file).unwrap();
    drop(cut);
    // Another call settles: it also does what the cut-off call left.
    let next = opfs.prepare(std::slice::from_ref(&other)).await.unwrap();
    storage.append(&other, b"z").unwrap();
    opfs.settle(&next).await.unwrap();
    drop(next);
    assert_eq!(on_disk(&db, &file).await.as_deref(), Some(&b"sealed"[..]));
    assert_eq!(on_disk(&db, &part).await, None);
    assert!(
        free(&db, &file).await,
        "no handle of the renamed file stays"
    );
    assert!(free(&db, &other).await, "nor of the other call's file");
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_failed_rename_a_cut_off_call_left_does_not_fail_the_next_call() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let (part, file, other) = (named("q.part"), named("q"), named("r"));
    let mut storage = opfs.storage();
    let made = opfs.prepare(std::slice::from_ref(&part)).await.unwrap();
    storage.append(&part, b"sealed").unwrap();
    opfs.settle(&made).await.unwrap();
    drop(made);

    let cut = opfs.prepare(&[part.clone(), file.clone()]).await.unwrap();
    storage.rename(&part, &file).unwrap();
    drop(cut);
    // The cut-off call's `.part` goes from OPFS, so its move fails.
    JsFuture::from(stored_remove(&db, &part)).await.unwrap();
    let next = opfs.prepare(std::slice::from_ref(&other)).await.unwrap();
    storage.append(&other, b"z").unwrap();
    let settled = opfs.settle(&next).await;
    assert!(
        settled.is_ok(),
        "the next call's own write went through: {settled:?}"
    );
    drop(next);
    assert_eq!(on_disk(&db, &other).await.as_deref(), Some(&b"z"[..]));
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_call_learns_that_a_move_of_its_file_failed_when_another_call_settled_it() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let (part, file) = (named("p.part"), named("p"));
    let mut storage = opfs.storage();
    let made = opfs.prepare(std::slice::from_ref(&part)).await.unwrap();
    storage.append(&part, b"sealed").unwrap();
    opfs.settle(&made).await.unwrap();
    drop(made);

    // The tidying holds the listed `.part` while its download finishes.
    let tidying = opfs.prepare(&[part.clone(), file.clone()]).await.unwrap();
    let download = opfs.prepare(&[part.clone(), file.clone()]).await.unwrap();
    storage.rename(&part, &file).unwrap();
    JsFuture::from(stored_remove(&db, &part)).await.unwrap();
    let (tidied, downloaded) = tokio::join!(opfs.settle(&tidying), opfs.settle(&download));
    assert!(tidied.is_err(), "the tidying settled the failed move");
    assert!(downloaded.is_err(), "the download learns its move failed");
    drop((tidying, download));
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_name_a_call_renamed_away_is_absent_to_other_calls_until_it_settles() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let (part, file, other) = (named("m.part"), named("m"), named("n"));
    let mut storage = opfs.storage();
    let made = opfs.prepare(std::slice::from_ref(&part)).await.unwrap();
    storage.append(&part, b"sealed").unwrap();
    opfs.settle(&made).await.unwrap();
    drop(made);

    // A download renames its `.part` to the file's name; before it
    // settles, another call ends, and a third prepares the old name, as
    // the tidying after a takeover does.
    let download = opfs.prepare(&[part.clone(), file.clone()]).await.unwrap();
    storage.rename(&part, &file).unwrap();
    drop(opfs.prepare(std::slice::from_ref(&other)).await.unwrap());
    let tidying = opfs.prepare(std::slice::from_ref(&part)).await.unwrap();
    assert_eq!(storage.size(&part).unwrap(), None, "the old name is absent");
    let settled = opfs.settle(&download).await;
    assert!(settled.is_ok(), "the move went through: {settled:?}");
    drop((download, tidying));
    assert_eq!(on_disk(&db, &file).await.as_deref(), Some(&b"sealed"[..]));
    assert_eq!(on_disk(&db, &part).await, None);
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_name_a_call_removed_is_absent_to_other_calls_until_it_settles() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let (gone, other) = (named("r"), named("s"));
    let mut storage = opfs.storage();
    let made = opfs.prepare(std::slice::from_ref(&gone)).await.unwrap();
    storage.append(&gone, b"old").unwrap();
    opfs.settle(&made).await.unwrap();
    drop(made);

    let release = opfs.prepare(std::slice::from_ref(&gone)).await.unwrap();
    storage.remove(&gone).unwrap();
    drop(release);
    drop(opfs.prepare(std::slice::from_ref(&other)).await.unwrap());
    let later = opfs.prepare(std::slice::from_ref(&gone)).await.unwrap();
    assert_eq!(
        storage.size(&gone).unwrap(),
        None,
        "the removed name is absent"
    );
    let settled = opfs.settle(&later).await;
    assert!(settled.is_ok(), "the remove went through: {settled:?}");
    drop(later);
    assert_eq!(on_disk(&db, &gone).await, None);
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_name_whose_move_failed_reads_as_present_again() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let (part, file) = (named("f.part"), named("f"));
    let mut storage = opfs.storage();
    let made = opfs.prepare(std::slice::from_ref(&part)).await.unwrap();
    storage.append(&part, b"sealed").unwrap();
    opfs.settle(&made).await.unwrap();
    drop(made);

    let download = opfs.prepare(&[part.clone(), file.clone()]).await.unwrap();
    storage.rename(&part, &file).unwrap();
    // The tidying prepares the old name meanwhile, and holds it as absent.
    let tidying = opfs.prepare(std::slice::from_ref(&part)).await.unwrap();
    // The `.part` goes from OPFS behind the store's back, so its move
    // fails in every engine.
    JsFuture::from(stored_remove(&db, &part)).await.unwrap();
    assert!(opfs.settle(&download).await.is_err(), "the move failed");
    drop(download);
    // A file under the old name, as the `.part` would be had the move
    // failed with the file in place, is found by the next call: the name no
    // longer stands for an absent file.
    JsFuture::from(stored_write(&db, &part, b"again"))
        .await
        .unwrap();
    let again = opfs.prepare(std::slice::from_ref(&part)).await.unwrap();
    assert_eq!(storage.size(&part).unwrap(), Some(5), "present again");
    drop((again, tidying));
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_what_a_dropped_settling_left_the_next_one_does() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let (a, b, b_to, c) = (named("d1"), named("d2.part"), named("d2"), named("d3"));
    let mut storage = opfs.storage();
    let made = opfs.prepare(&[a.clone(), b.clone()]).await.unwrap();
    storage.append(&a, b"A").unwrap();
    storage.append(&b, b"B").unwrap();
    opfs.settle(&made).await.unwrap();
    drop(made);

    // A call removes `a`, renames `b` and creates `c`; the app drops its
    // future while the first step runs.
    let call = opfs
        .prepare(&[a.clone(), b.clone(), b_to.clone(), c.clone()])
        .await
        .unwrap();
    storage.remove(&a).unwrap();
    storage.rename(&b, &b_to).unwrap();
    storage.append(&c, b"C").unwrap();
    tokio::select! {
        biased;
        _ = opfs.settle(&call) => panic!("the settling ended before it was dropped"),
        () = crate::sync::time::sleep(std::time::Duration::ZERO) => {}
    }
    drop(call);
    // The next call's settling does the rest.
    let next = opfs.prepare(std::slice::from_ref(&b_to)).await.unwrap();
    let settled = opfs.settle(&next).await;
    assert!(settled.is_ok(), "{settled:?}");
    let mut buf = [0; 1];
    assert_eq!(
        storage.read(&b_to, 0, &mut buf).unwrap(),
        1,
        "the renamed file reads"
    );
    drop(next);
    assert_eq!(on_disk(&db, &a).await, None, "removed");
    assert_eq!(on_disk(&db, &b).await, None, "moved away");
    assert_eq!(
        on_disk(&db, &b_to).await.as_deref(),
        Some(&b"B"[..]),
        "moved"
    );
    assert_eq!(
        on_disk(&db, &c).await.as_deref(),
        Some(&b"C"[..]),
        "created"
    );
}
