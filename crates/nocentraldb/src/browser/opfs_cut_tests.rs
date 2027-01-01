//! A browser's store of stored files when a step fails or its call ends
//! midway (pm, 2026-12-30, NOC-853): a file whose creation failed is gone,
//! not written by a later settling, and a call dropped while it opens a
//! file leaves no handle behind. Node has no OPFS, so these run in the
//! `sdk-keys` step of browser-view.yml, in Chromium.

use ncdb_core::file_store::Storage;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::wasm_bindgen_test as test;

use super::fresh;
use super::opfs_files::{free, named, on_disk, stored_write};
use crate::stored_file::opfs::Opfs;

#[wasm_bindgen(inline_js = r#"
async function spaceOf(db, name, create) {
    let dir = await navigator.storage.getDirectory();
    for (const part of [".nocentraldb-files", db, ...name.split("/").slice(0, -1)])
        dir = await dir.getDirectoryHandle(part, { create });
    return dir;
}
export async function storedFolder(db, name) {
    await (await spaceOf(db, name, true)).getDirectoryHandle(name.split("/").pop(), { create: true });
}
export async function storedUnfolder(db, name) {
    await (await spaceOf(db, name, false)).removeEntry(name.split("/").pop());
}
let letOpen = null;
export function holdNextOpen() {
    const proto = FileSystemFileHandle.prototype;
    const original = proto.createSyncAccessHandle;
    const held = new Promise((resolve) => { letOpen = resolve; });
    return new Promise((started) => {
        proto.createSyncAccessHandle = function (...args) {
            proto.createSyncAccessHandle = original;
            started();
            const opened = original.apply(this, args);
            return held.then(() => opened);
        };
    });
}
export function letTheOpenEnd() {
    letOpen();
}
"#)]
extern "C" {
    /// Puts a folder where the file `name` would be: creating it fails.
    #[wasm_bindgen(js_name = storedFolder)]
    fn stored_folder(db: &str, name: &str) -> js_sys::Promise;
    #[wasm_bindgen(js_name = storedUnfolder)]
    fn stored_unfolder(db: &str, name: &str) -> js_sys::Promise;
    /// Holds the next handle opened back until [`let_the_open_end`]; the
    /// promise settles once that open started.
    #[wasm_bindgen(js_name = holdNextOpen)]
    fn hold_next_open() -> js_sys::Promise;
    #[wasm_bindgen(js_name = letTheOpenEnd)]
    fn let_the_open_end();
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_file_whose_creation_failed_is_gone_and_no_later_settling_writes_it() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let name = named("c1");
    let mut storage = opfs.storage();
    let call = opfs.prepare(std::slice::from_ref(&name)).await.unwrap();
    JsFuture::from(stored_folder(&db, &name)).await.unwrap();
    storage.append(&name, b"C").unwrap();
    assert!(opfs.settle(&call).await.is_err(), "the creation failed");
    assert_eq!(storage.size(&name).unwrap(), None, "the file is gone");

    // With the way clear, the next settling writes nothing.
    JsFuture::from(stored_unfolder(&db, &name)).await.unwrap();
    let next = opfs.prepare(std::slice::from_ref(&name)).await.unwrap();
    let settled = opfs.settle(&next).await;
    assert!(settled.is_ok(), "{settled:?}");
    drop((call, next));
    assert_eq!(on_disk(&db, &name).await, None, "nothing was written");
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_call_dropped_while_it_opens_a_file_leaves_no_handle_behind() {
    let db = fresh("files");
    let opfs = Opfs::open(&db).await.unwrap();
    let name = named("o1");
    JsFuture::from(stored_write(&db, &name, b"O"))
        .await
        .unwrap();
    // The call is dropped while its handle is being opened.
    let started = JsFuture::from(hold_next_open());
    tokio::select! {
        biased;
        _ = opfs.prepare(std::slice::from_ref(&name)) => panic!("the open was not held"),
        started = started => started.unwrap(),
    };
    let_the_open_end();
    // The open has come back by now.
    crate::sync::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(
        free(&db, &name).await,
        "the dropped call left its handle open"
    );
    let next = opfs.prepare(std::slice::from_ref(&name)).await;
    assert!(
        next.is_ok(),
        "the next call opens the file: {:?}",
        next.err()
    );
}
