//! Deleting a database of a native host by its name (NOC-531): a closed
//! one goes with its key file, an open one is refused, and a name is
//! checked by the browser's rule, as `open` checks it.

use ncdb_core::cbor::Value;

use super::shared::{Dir, page};
use super::{code, map, ok, text};
use crate::ErrorCode;
use crate::bridge::Databases;

fn run<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn a_closed_database_is_deleted_with_its_key_file() {
    let dir = Dir::new("delete");
    let databases = Databases::with_key_files(&dir.0);
    let mut session = databases.session();
    ok(&mut session, "open", map(&page("notes")));
    assert_eq!(ok(&mut session, "close", map(&[])), Value::Null);
    drop(session);
    assert!(dir.0.join("notes").is_dir());

    run(databases.delete("notes", false)).unwrap();

    assert!(!dir.0.join("notes").exists(), "the database is gone");
    assert!(!dir.0.join("notes.keys").exists(), "its key file is gone");
}

#[test]
fn an_open_database_is_refused_and_kept() {
    let dir = Dir::new("delete-open");
    let databases = Databases::with_key_files(&dir.0);
    let mut session = databases.session();
    ok(&mut session, "open", map(&page("notes")));

    let error = run(databases.delete("notes", true)).unwrap_err();

    assert_eq!(error.code(), ErrorCode::InvalidValue);
    assert!(dir.0.join("notes").join("nocentraldb.sqlite").exists());
    assert!(dir.0.join("notes.keys").exists());
}

#[test]
fn a_name_breaking_the_browsers_rule_is_refused() {
    let dir = Dir::new("delete-name");
    let databases = Databases::with_key_files(&dir.0);
    for name in ["", "../up", "a/b", "Upper"] {
        let error = run(databases.delete(name, false)).unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidValue, "{name:?}");
    }
}

#[test]
fn key_files_kept_in_a_directory_of_their_own_are_deleted_there() {
    let dir = Dir::new("delete-keys");
    let keys = Dir::new("delete-keys-dir");
    let databases = Databases::new(&dir.0).key_files(&keys.0);
    let mut session = databases.session();
    ok(&mut session, "open", map(&page("notes")));
    drop(session);
    assert!(
        keys.0.join("notes.keys").exists(),
        "the keys are in their directory"
    );

    run(databases.delete("notes", false)).unwrap();

    assert!(!dir.0.join("notes").exists());
    assert!(!keys.0.join("notes.keys").exists());
}

#[test]
fn a_session_deletes_a_closed_database_by_its_name() {
    let dir = Dir::new("delete-call");
    let databases = Databases::with_key_files(&dir.0);
    let mut first = databases.session();
    ok(&mut first, "open", map(&page("notes")));
    drop(first);

    let mut session = databases.session();
    let args = map(&[
        ("name", text("notes")),
        ("discardUnconfirmed", Value::Bool(false)),
    ]);
    assert_eq!(ok(&mut session, "deleteDatabase", args), Value::Null);

    assert!(!dir.0.join("notes").exists());
    assert!(!dir.0.join("notes.keys").exists());
}

#[test]
fn a_session_cannot_delete_the_database_it_has_open() {
    let dir = Dir::new("delete-own");
    let databases = Databases::with_key_files(&dir.0);
    let mut session = databases.session();
    ok(&mut session, "open", map(&page("notes")));

    let args = map(&[("name", text("notes"))]);
    assert_eq!(code(&mut session, "deleteDatabase", args), "invalidValue");
    assert!(dir.0.join("notes").join("nocentraldb.sqlite").exists());
}
