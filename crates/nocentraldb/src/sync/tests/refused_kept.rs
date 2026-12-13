//! A change the relay refused exists only on this device, so it is kept
//! in what the copy would lose (nexus-flow NXS-475, NOC-949): RFC 0006,
//! "What the SDK reports", counts every change of this member without a
//! relay position in `db.durability`, and RFC 0009, "Deleting a database",
//! refuses to delete a database that holds one unless the app discards it.
//! Two setups, both of a relay that holds none of the member's changes:
//! one refuses every genesis with `not_allowed`, the other does not know
//! the space and answers `unknown_space`.

use super::fake::{FakeRelay, Trouble};
use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::durability::Storage;
use crate::error::ErrorCode;
use crate::value::Value;

/// A database at a directory of `dir`, with its keys in a key file there,
/// that created a space and wrote a task while syncing with a relay that
/// refuses every pushed change with `code`; it stays open until the relay
/// refused them.
async fn refused(
    dir: &TempDir,
    code: &'static str,
) -> (Db, std::path::PathBuf, std::path::PathBuf) {
    let relay = FakeRelay::start(Trouble::RejectPush(code)).await;
    let root = dir.database().parent().expect("a directory").to_owned();
    let (data, key_file) = (root.join("data"), root.join("member.keys"));
    let options = OpenOptions::new(LOCK)
        .path(&data)
        .key_file(&key_file)
        .relay(&relay.url());
    let db = Db::open(options).await.expect("the database opens");
    let space = db.spaces().create().await.unwrap();
    space
        .write(|tx| {
            tx.create("tasks", [("title", Value::from("refused"))])?;
            Ok(())
        })
        .await
        .unwrap();
    eventually("the relay refused every change", || {
        let status = db.sync().current();
        status.refused > 0 && status.refused == db.durability().unconfirmed
    })
    .await;
    (db, data, key_file)
}

/// The durability of a database whose every change the relay refused with
/// `code` counts each of them, from the oldest on.
async fn durability_counts_them(code: &'static str) {
    let dir = TempDir::new();
    let (db, _, _) = refused(&dir, code).await;
    let durability = db.durability();
    assert_eq!(durability.storage, Storage::Persistent);
    assert_eq!(durability.unconfirmed, db.sync().current().refused);
    assert!(durability.unconfirmed >= 2, "the genesis and the write");
    assert!(
        durability.oldest_unconfirmed_at.is_some(),
        "the time of the oldest refused change"
    );
}

/// Once closed, the database whose every change the relay refused with
/// `code` is kept unless the app discards them.
async fn delete_keeps_it(code: &'static str) {
    let dir = TempDir::new();
    let (db, data, key_file) = refused(&dir, code).await;
    drop(db);
    let keep = crate::DeleteDatabase {
        key_file: Some(key_file.clone()),
        ..crate::DeleteDatabase::default()
    };
    // The sync task lets the database go soon after the handle is dropped;
    // until then, the delete is refused because the database is open.
    let mut refused = None;
    let start = std::time::Instant::now();
    while refused.is_none() {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(20),
            "the database never closed"
        );
        let error = crate::delete_database_with(&data, keep.clone())
            .await
            .expect_err("a database with refused changes is kept");
        if error.to_string() == crate::texts::error::DELETE_DATABASE_OPEN {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        } else {
            refused = Some(error);
        }
    }
    let refused = refused.expect("the refusal");
    assert_eq!(refused.code(), ErrorCode::InvalidValue, "{refused}");
    assert!(refused.to_string().contains("discard"), "{refused}");
    assert!(data.join(crate::db::DATABASE_FILE).exists());
    assert!(key_file.exists());

    let discard = crate::DeleteDatabase {
        discard_unconfirmed: true,
        ..keep
    };
    crate::delete_database_with(&data, discard).await.unwrap();
    assert!(!data.exists());
    assert!(!key_file.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn durability_counts_every_genesis_the_relay_refused_with_not_allowed() {
    durability_counts_them("not_allowed").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn durability_counts_every_change_a_relay_that_does_not_know_the_space_refused() {
    durability_counts_them("unknown_space").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_database_whose_geneses_the_relay_refused_with_not_allowed_is_kept_on_delete() {
    delete_keeps_it("not_allowed").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_database_whose_changes_a_relay_that_does_not_know_the_space_refused_is_kept_on_delete() {
    delete_keeps_it("unknown_space").await;
}
