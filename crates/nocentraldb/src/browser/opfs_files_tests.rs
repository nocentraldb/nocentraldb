//! A browser's stored files on OPFS (RFC 0022, "On a member"; pm,
//! 2026-12-29, NOC-853): they lie in `.nocentraldb-files/<name>`; a call
//! reads and writes through the handles its preparation opened, and its
//! renames, removes and new files happen when it settles; a lease keeps a
//! handle open, shared with every other lease of the name, and the last one
//! closes it. Node has no OPFS, so these run in the `sdk-keys` step of
//! browser-view.yml, in Chromium.

use ncdb_core::file_store::Storage;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::wasm_bindgen_test as test;

use super::fresh;
use crate::stored_file::opfs::Opfs;

#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
const fileOf = async (db, name) => {
    let dir = await navigator.storage.getDirectory();
    for (const part of [".nocentraldb-files", db, ...name.split("/").slice(0, -1)])
        dir = await dir.getDirectoryHandle(part);
    return dir.getFileHandle(name.split("/").pop());
};
export async function storedBytes(db, name) {
    try {
        const file = await (await fileOf(db, name)).getFile();
        return new Uint8Array(await file.arrayBuffer());
    } catch {
        return null;
    }
}
export async function storedWrite(db, name, bytes) {
    let dir = await navigator.storage.getDirectory();
    for (const part of [".nocentraldb-files", db, ...name.split("/").slice(0, -1)])
        dir = await dir.getDirectoryHandle(part, { create: true });
    const file = await dir.getFileHandle(name.split("/").pop(), { create: true });
    const handle = await file.createSyncAccessHandle();
    handle.write(bytes, { at: 0 });
    handle.flush();
    handle.close();
}
export async function storedRemove(db, name) {
    let dir = await navigator.storage.getDirectory();
    for (const part of [".nocentraldb-files", db, ...name.split("/").slice(0, -1)])
        dir = await dir.getDirectoryHandle(part);
    await dir.removeEntry(name.split("/").pop());
}
export async function storedFree(db, name) {
    const file = await fileOf(db, name);
    try {
        (await file.createSyncAccessHandle()).close();
        return true;
    } catch {
        return false;
    }
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = storedBytes)]
    fn stored_bytes(db: &str, name: &str) -> js_sys::Promise;
    #[wasm_bindgen(js_name = storedWrite)]
    fn stored_write(db: &str, name: &str, bytes: &[u8]) -> js_sys::Promise;
    #[wasm_bindgen(js_name = storedRemove)]
    fn stored_remove(db: &str, name: &str) -> js_sys::Promise;
    #[wasm_bindgen(js_name = storedFree)]
    fn stored_free(db: &str, name: &str) -> js_sys::Promise;
}

/// The bytes of `name` in the folder of the database `db`, read straight
/// from OPFS, or `None` when it is not there.
async fn on_disk(db: &str, name: &str) -> Option<Vec<u8>> {
    let value = JsFuture::from(stored_bytes(db, name)).await.unwrap();
    (!value.is_null()).then(|| js_sys::Uint8Array::new(&value).to_vec())
}

/// Whether another worker could open `name` now: no handle is left open.
async fn free(db: &str, name: &str) -> bool {
    JsFuture::from(stored_free(db, name))
        .await
        .unwrap()
        .is_truthy()
}

const SPACE: &str = "000102030405060708090a0b0c0d0eff";

fn named(file: &str) -> String {
    format!("{SPACE}/{file}")
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_new_file_is_written_into_the_database_s_hidden_folder_as_its_call_settles() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let name = named("a.adding");
    let lease = opfs.prepare(std::slice::from_ref(&name)).await.unwrap();
    let mut storage = opfs.storage();
    assert_eq!(storage.size(&name).unwrap(), None);
    storage.append(&name, b"abc").unwrap();
    storage.append(&name, b"de").unwrap();
    assert_eq!(storage.size(&name).unwrap(), Some(5));
    assert_eq!(on_disk(&db, &name).await, None, "not before it settles");
    opfs.settle(&lease).await.unwrap();
    drop(lease);
    assert_eq!(on_disk(&db, &name).await.as_deref(), Some(&b"abcde"[..]));
    assert!(free(&db, &name).await, "the last lease closed its handle");

    // A later call reads it back and appends through its handle.
    let lease = opfs.prepare(std::slice::from_ref(&name)).await.unwrap();
    let mut buf = [0; 8];
    assert_eq!(storage.read(&name, 1, &mut buf).unwrap(), 4);
    assert_eq!(&buf[..4], b"bcde");
    storage.append(&name, b"f").unwrap();
    opfs.settle(&lease).await.unwrap();
    drop(lease);
    assert_eq!(on_disk(&db, &name).await.as_deref(), Some(&b"abcdef"[..]));
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_rename_and_a_remove_happen_as_their_call_settles() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let (part, file, other) = (named("f.part"), named("f"), named("g"));
    let names = [part.clone(), file.clone(), other.clone()];
    let lease = opfs.prepare(&names).await.unwrap();
    let mut storage = opfs.storage();
    storage.append(&part, b"sealed").unwrap();
    storage.append(&other, b"x").unwrap();
    opfs.settle(&lease).await.unwrap();
    drop(lease);

    let lease = opfs.prepare(&names).await.unwrap();
    storage.rename(&part, &file).unwrap();
    storage.remove(&other).unwrap();
    // The call sees the rename and the remove at once.
    assert_eq!(storage.size(&part).unwrap(), None);
    assert_eq!(storage.size(&file).unwrap(), Some(6));
    assert_eq!(storage.size(&other).unwrap(), None);
    opfs.settle(&lease).await.unwrap();
    // A lease that holds the renamed file reads it under its new name.
    let mut buf = [0; 6];
    assert_eq!(storage.read(&file, 0, &mut buf).unwrap(), 6);
    drop(lease);
    assert_eq!(on_disk(&db, &part).await, None);
    assert_eq!(on_disk(&db, &file).await.as_deref(), Some(&b"sealed"[..]));
    assert_eq!(on_disk(&db, &other).await, None);
    assert!(free(&db, &file).await);
}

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
async fn opfs_two_leases_of_one_name_share_its_handle_and_the_last_closes_it() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let name = named("h");
    let first = opfs.prepare(std::slice::from_ref(&name)).await.unwrap();
    opfs.storage().append(&name, b"1").unwrap();
    opfs.settle(&first).await.unwrap();
    // A second preparation while the first holds it, as a reader and an
    // info call of the same file do.
    let second = opfs.prepare(std::slice::from_ref(&name)).await.unwrap();
    assert_eq!(opfs.storage().size(&name).unwrap(), Some(1));
    drop(first);
    assert!(!free(&db, &name).await, "the second lease still holds it");
    assert_eq!(opfs.storage().size(&name).unwrap(), Some(1));
    drop(second);
    assert!(free(&db, &name).await);
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_name_no_call_prepared_is_an_error_and_the_folder_lists_its_files() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    assert!(opfs.storage().size(&named("never")).is_err());
    let names = [
        named("b"),
        named("a.part"),
        format!("{}/c", "ff".repeat(16)),
    ];
    let lease = opfs.prepare(&names).await.unwrap();
    for name in &names {
        opfs.storage().append(name, b"z").unwrap();
    }
    opfs.settle(&lease).await.unwrap();
    drop(lease);
    let mut expected = names.to_vec();
    expected.sort();
    assert_eq!(opfs.list().await.unwrap(), expected);
}

const LOCK: &str = include_str!("../../tests/model/model.lock.json");

/// The test model with `tasks.original`, a stored file.
fn lock() -> String {
    LOCK.replacen(
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "original": { "rule": 1, "since": 1, "type": "ncdb/file" },"#,
        1,
    )
}

/// The bytes of `file`, read through the SDK.
async fn read_all(space: &crate::Space, file: &crate::File) -> Vec<u8> {
    use std::io::Read;
    let mut bytes = Vec::new();
    space
        .files()
        .reader(file)
        .await
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_stored_file_added_in_a_browser_reads_back_and_stays_across_a_reopen() {
    use crate::{Db, FileMeta, FileState, OpenOptions};
    let name = fresh("files");
    let content: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let (space_id, file) = {
        let db = Db::open(OpenOptions::new(&lock()).browser(&name))
            .await
            .unwrap();
        let space = db.spaces().create().await.unwrap();
        let meta = FileMeta::new(content.len() as u64)
            .name("whiteboard.jpg")
            .media_type("image/jpeg");
        let file = space
            .files()
            .add(std::io::Cursor::new(content.clone()), meta)
            .await
            .unwrap();
        space
            .create("tasks", [("original", crate::Value::from(file.clone()))])
            .await
            .unwrap();
        assert_eq!(space.files().open(&file).await.unwrap(), FileState::Here);
        assert_eq!(read_all(&space, &file).await, content);
        let on = format!("{}/{}", space.id(), file.id());
        assert!(
            on_disk(&name, &on).await.is_some(),
            "the sealed file lies in the database's folder"
        );
        (space.id().clone(), file)
    };
    // A second opening holds it as the first left it.
    let db = Db::open(OpenOptions::new(&lock()).browser(&name))
        .await
        .unwrap();
    let space = db.spaces().get(space_id).await.unwrap();
    assert_eq!(space.files().open(&file).await.unwrap(), FileState::Here);
    assert_eq!(read_all(&space, &file).await, content);
}

/// A database of a fresh member of the harness's account, syncing with
/// its relay: on OPFS at `browser`, else in memory.
async fn member(browser: Option<&str>) -> crate::Db {
    use ed25519_dalek::SigningKey;
    let lock = lock();
    let options = crate::OpenOptions::new(&lock).relay(super::sync::RELAY);
    let (signing, agreement) = (*crate::keys::random(), *crate::keys::random());
    let account = SigningKey::from_bytes(&super::sync::ACCOUNT);
    let opened = match browser {
        Some(name) => {
            let keys = crate::keys::Keys::of_account(
                crate::keys::Secrets::new(signing, agreement),
                account,
            );
            crate::browser::open::open_as(options.browser(name), name, keys).await
        }
        None => crate::Db::open_as(options.in_memory(), signing, agreement, account).await,
    };
    opened.expect("a database with a relay opens in the browser")
}

/// Waits until `done` holds, for up to 20 seconds.
async fn eventually(what: &str, mut done: impl AsyncFnMut() -> bool) {
    let start = crate::sync::time::Instant::now();
    while !done().await {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(20),
            "{what}: not in time"
        );
        crate::sync::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

#[test]
#[ignore = "needs the harness's relay: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_stored_file_another_member_added_is_kept_on_opfs_and_released() {
    use crate::members::{AddMember, Role};
    use crate::{File, FileMeta, FileState, Value};
    let name = fresh("files");
    let a = member(None).await;
    let b = member(Some(&name)).await;
    let project = a.spaces().create().await.unwrap();
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    project
        .members()
        .add(&b.invitation().await, writer)
        .await
        .unwrap();
    let content: Vec<u8> = (0..200_000u32).map(|i| (i % 249) as u8).collect();
    let file = project
        .files()
        .add(
            std::io::Cursor::new(content.clone()),
            FileMeta::new(content.len() as u64).media_type("image/jpeg"),
        )
        .await
        .unwrap();
    let task = project
        .create("tasks", [("original", Value::from(file.clone()))])
        .await
        .unwrap()
        .ids[0];
    // B holds the task, and its reference, before the bytes.
    let mut theirs: Option<(crate::Space, File)> = None;
    eventually("B holds A's task", async || {
        let Ok(space) = b.spaces().get(project.id()).await else {
            return false;
        };
        let Ok(Some(object)) = space.get("tasks", task).await else {
            return false;
        };
        let Ok(Some(file)) = object.get::<File>("original") else {
            return false;
        };
        theirs = Some((space, file));
        true
    })
    .await;
    let (space, file) = theirs.unwrap();
    space.files().keep(&file).await.unwrap();
    assert_eq!(space.files().open(&file).await.unwrap(), FileState::Here);
    assert_eq!(read_all(&space, &file).await, content);
    let on = format!("{}/{}", project.id(), file.id());
    assert!(on_disk(&name, &on).await.is_some(), "kept on OPFS");
    assert_eq!(on_disk(&name, &format!("{on}.part")).await, None);

    space.files().release(&file).await.unwrap();
    assert_ne!(space.files().open(&file).await.unwrap(), FileState::Here);
    assert_eq!(on_disk(&name, &on).await, None, "released from OPFS");
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_the_first_file_call_of_an_opening_tidies_what_a_killed_tab_left_behind() {
    use crate::{Db, FileMeta, FileState, OpenOptions};
    let name = fresh("files");
    let content = vec![7u8; 5000];
    let (space_id, file) = {
        let db = Db::open(OpenOptions::new(&lock()).browser(&name))
            .await
            .unwrap();
        let space = db.spaces().create().await.unwrap();
        let file = space
            .files()
            .add(
                std::io::Cursor::new(content.clone()),
                FileMeta::new(content.len() as u64),
            )
            .await
            .unwrap();
        space
            .create("tasks", [("original", crate::Value::from(file.clone()))])
            .await
            .unwrap();
        (space.id(), file)
    };
    // A tab killed while it added a file leaves its `.adding` behind.
    let leftover = format!("{space_id}/{}.adding", "5c".repeat(16));
    JsFuture::from(stored_write(&name, &leftover, &[1, 2, 3]))
        .await
        .unwrap();
    let db = Db::open(OpenOptions::new(&lock()).browser(&name))
        .await
        .unwrap();
    let space = db.spaces().get(space_id).await.unwrap();
    assert!(
        on_disk(&name, &leftover).await.is_some(),
        "opening touches nothing"
    );
    // The first file call answers at once, and the tidying follows it.
    assert_eq!(space.files().open(&file).await.unwrap(), FileState::Here);
    let start = crate::sync::time::Instant::now();
    while on_disk(&name, &leftover).await.is_some() {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "the tidying removed the leftover add"
        );
        crate::sync::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(read_all(&space, &file).await, content);
}

/// Opens `name` again, makes its first file call, and waits until its
/// tidying ended: it removes the leftover add `marker` of `space` last
/// put there.
async fn reopened_and_tidied(name: &str, space: crate::SpaceId, file: &crate::File) -> crate::Db {
    use crate::{Db, OpenOptions};
    let marker = format!("{space}/{}.adding", "6d".repeat(16));
    JsFuture::from(stored_write(name, &marker, &[9]))
        .await
        .unwrap();
    let db = Db::open(OpenOptions::new(&lock()).browser(name))
        .await
        .unwrap();
    let handle = db.spaces().get(space).await.unwrap();
    let _ = handle.files().open(file).await.unwrap();
    let start = crate::sync::time::Instant::now();
    while on_disk(name, &marker).await.is_some() {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "the tidying ended"
        );
        crate::sync::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    db
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_file_added_before_a_takeover_is_written_after_it_and_stays() {
    use crate::{Db, FileMeta, FileState, OpenOptions};
    let name = fresh("files");
    let content = vec![5u8; 9_000];
    // The page adds an image, then another tab takes the database over
    // before the page's write: this core is given up.
    let (space_id, file) = {
        let db = Db::open(OpenOptions::new(&lock()).browser(&name))
            .await
            .unwrap();
        let space = db.spaces().create().await.unwrap();
        let file = space
            .files()
            .add(
                std::io::Cursor::new(content.clone()),
                FileMeta::new(content.len() as u64),
            )
            .await
            .unwrap();
        (space.id(), file)
    };
    let db = reopened_and_tidied(&name, space_id, &file).await;
    let space = db.spaces().get(space_id).await.unwrap();
    assert_eq!(space.files().open(&file).await.unwrap(), FileState::Here);
    space
        .create("tasks", [("original", crate::Value::from(file.clone()))])
        .await
        .unwrap();
    assert_eq!(read_all(&space, &file).await, content);
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_file_no_write_set_for_24_hours_is_deleted_by_the_tidying() {
    use crate::{Db, FileMeta, FileState, OpenOptions};
    let name = fresh("files");
    let (space_id, old, recent) = {
        let db = Db::open(OpenOptions::new(&lock()).browser(&name))
            .await
            .unwrap();
        let space = db.spaces().create().await.unwrap();
        let files = space.files();
        let old = files
            .add(std::io::Cursor::new(vec![1u8; 700]), FileMeta::new(700))
            .await
            .unwrap();
        let recent = files
            .add(std::io::Cursor::new(vec![2u8; 800]), FileMeta::new(800))
            .await
            .unwrap();
        // The first was added 25 hours ago.
        let at = crate::clock::now_millis() - 25 * 3_600_000;
        crate::db::lock(&db.inner)
            .view
            .note_stored_file_reference(space.id().0, old.file_id(), &old.reference().encode(), at)
            .unwrap();
        (space.id(), old, recent)
    };
    let db = reopened_and_tidied(&name, space_id, &recent).await;
    let space = db.spaces().get(space_id).await.unwrap();
    assert_ne!(space.files().open(&old).await.unwrap(), FileState::Here);
    assert_eq!(
        on_disk(&name, &format!("{space_id}/{}", old.id())).await,
        None,
        "its sealed bytes are gone"
    );
    assert_eq!(space.files().open(&recent).await.unwrap(), FileState::Here);
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_save_writes_a_file_on_opfs_into_a_sink() {
    use crate::{Db, FileMeta, OpenOptions};
    let name = fresh("files");
    let db = Db::open(OpenOptions::new(&lock()).browser(&name))
        .await
        .unwrap();
    let space = db.spaces().create().await.unwrap();
    let content: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let file = space
        .files()
        .add(
            std::io::Cursor::new(content.clone()),
            FileMeta::new(content.len() as u64),
        )
        .await
        .unwrap();
    let mut sink = Vec::new();
    space.files().save(&file, &mut sink).await.unwrap();
    assert_eq!(sink, content);
    let on = format!("{}/{}", space.id(), file.id());
    assert!(free(&name, &on).await, "save let its handle go");
}

#[test]
#[ignore = "needs the harness's relay: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_file_added_on_opfs_goes_up_and_another_member_reads_it() {
    use crate::members::{AddMember, Role};
    use crate::{File, FileMeta, FileState, Value};
    let name = fresh("files");
    let a = member(None).await;
    let b = member(Some(&name)).await;
    let project = a.spaces().create().await.unwrap();
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    project
        .members()
        .add(&b.invitation().await, writer)
        .await
        .unwrap();
    let mut ours: Option<crate::Space> = None;
    eventually("B holds the space", async || {
        let Ok(space) = b.spaces().get(project.id()).await else {
            return false;
        };
        ours = Some(space);
        true
    })
    .await;
    let space = ours.unwrap();
    // B adds the file on OPFS and sets it; its upload reads it from there.
    let content: Vec<u8> = (0..200_000u32).map(|i| (i % 241) as u8).collect();
    let file = space
        .files()
        .add(
            std::io::Cursor::new(content.clone()),
            FileMeta::new(content.len() as u64).media_type("image/jpeg"),
        )
        .await
        .unwrap();
    let task = space
        .create("tasks", [("original", Value::from(file.clone()))])
        .await
        .unwrap()
        .ids[0];
    let mut theirs: Option<File> = None;
    eventually("A holds B's task", async || {
        let Ok(Some(object)) = project.get("tasks", task).await else {
            return false;
        };
        let Ok(Some(file)) = object.get::<File>("original") else {
            return false;
        };
        theirs = Some(file);
        true
    })
    .await;
    let file = theirs.unwrap();
    project.files().keep(&file).await.unwrap();
    assert_eq!(project.files().open(&file).await.unwrap(), FileState::Here);
    assert_eq!(read_all(&project, &file).await, content);
}
