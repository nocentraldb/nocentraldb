//! Deleting a closed database in the browser (NOC-531): its file on OPFS
//! and its keys in IndexedDB. A database that reached a relay and holds
//! changes no relay confirmed is refused unless the app discards them, and
//! one this worker has open is never deleted. They need OPFS in a dedicated
//! worker, which Node lacks, so they are `#[ignore]`d in the gates as every
//! OPFS test of `browser::tests` is; the `sdk-keys` step of browser-view.yml
//! runs them with `--include-ignored` in Chromium.

use ncdb_core::view::browser::exists;
use wasm_bindgen_test::wasm_bindgen_test as test;

use super::{delete, fresh};
use crate::error::ErrorCode;
use crate::keys::browser::indexeddb::IndexedDb;
use crate::{Db, OpenOptions, Value};

const LOCK: &str = include_str!("../../tests/model/model.lock.json");

/// A database `name` with a space and a task: changes no relay confirmed.
/// It reached a relay when `reached` is true. Closed when it returns.
async fn written(name: &str, reached: bool) {
    let db = Db::open(OpenOptions::new(LOCK).browser(name))
        .await
        .unwrap();
    let space = db.spaces().create().await.unwrap();
    space
        .write(|tx| {
            tx.create("tasks", [("title", Value::from("Import"))])?;
            Ok(())
        })
        .await
        .unwrap();
    if reached {
        crate::db::lock(&db.inner)
            .view
            .set_relay_epoch([7; 16])
            .unwrap();
    }
}

fn file(name: &str) -> String {
    format!("/{name}/nocentraldb.sqlite")
}

/// Whether IndexedDB holds either key record of `name`.
async fn has_keys(name: &str) -> bool {
    let keys = IndexedDb::open(name).await.unwrap();
    let stored = crate::keys::browser::Records::read(&keys).await.unwrap();
    stored.wrapping_key.is_some() || stored.record.is_some()
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_a_database_that_never_reached_a_relay_is_deleted_with_its_keys() {
    let name = fresh("delete-local");
    written(&name, false).await;
    assert!(exists(&file(&name)).await.unwrap());

    delete(&name, false).await.unwrap();

    assert!(!exists(&file(&name)).await.unwrap(), "the file is gone");
    assert!(!has_keys(&name).await, "the keys are gone");
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_unconfirmed_changes_after_a_relay_are_refused_unless_discarded() {
    let name = fresh("delete-unconfirmed");
    written(&name, true).await;

    let refused = delete(&name, false).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
    assert!(exists(&file(&name)).await.unwrap(), "nothing is deleted");
    assert!(has_keys(&name).await);

    delete(&name, true).await.unwrap();
    assert!(!exists(&file(&name)).await.unwrap());
    assert!(!has_keys(&name).await);
}

#[test]
#[ignore = "needs OPFS in a dedicated worker: the sdk-keys step of browser-view.yml runs it in Chromium"]
async fn opfs_an_open_database_is_refused_and_kept() {
    let name = fresh("delete-open");
    let db = Db::open(OpenOptions::new(LOCK).browser(&name))
        .await
        .unwrap();

    let refused = delete(&name, true).await.unwrap_err();

    assert_eq!(refused.code(), ErrorCode::InvalidValue);
    assert!(exists(&file(&name)).await.unwrap());
    drop(db);
    delete(&name, false).await.unwrap();
    assert!(!exists(&file(&name)).await.unwrap());
}

#[test]
async fn a_name_that_is_not_allowed_is_refused() {
    let refused = delete("Not/Allowed", false).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
}
