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
    opfs.settle().await.unwrap();
    drop(lease);
    assert_eq!(on_disk(&db, &name).await.as_deref(), Some(&b"abcde"[..]));
    assert!(free(&db, &name).await, "the last lease closed its handle");

    // A later call reads it back and appends through its handle.
    let lease = opfs.prepare(std::slice::from_ref(&name)).await.unwrap();
    let mut buf = [0; 8];
    assert_eq!(storage.read(&name, 1, &mut buf).unwrap(), 4);
    assert_eq!(&buf[..4], b"bcde");
    storage.append(&name, b"f").unwrap();
    opfs.settle().await.unwrap();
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
    opfs.settle().await.unwrap();
    drop(lease);

    let lease = opfs.prepare(&names).await.unwrap();
    storage.rename(&part, &file).unwrap();
    storage.remove(&other).unwrap();
    // The call sees the rename and the remove at once.
    assert_eq!(storage.size(&part).unwrap(), None);
    assert_eq!(storage.size(&file).unwrap(), Some(6));
    assert_eq!(storage.size(&other).unwrap(), None);
    opfs.settle().await.unwrap();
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
async fn opfs_two_leases_of_one_name_share_its_handle_and_the_last_closes_it() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let name = named("h");
    let first = opfs.prepare(std::slice::from_ref(&name)).await.unwrap();
    opfs.storage().append(&name, b"1").unwrap();
    opfs.settle().await.unwrap();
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
    opfs.settle().await.unwrap();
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
