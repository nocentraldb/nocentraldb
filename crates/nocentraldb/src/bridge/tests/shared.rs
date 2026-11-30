//! Native sessions of the bridge (RFC 0020, "State in the core"): one
//! database per name under the host's directory, shared by every session
//! that opens it, and closed when its last session ends.

use std::path::PathBuf;

use ncdb_core::cbor::Value;

use super::{LOCK, as_text, code, event, field, map, ok, send, text};
use crate::bridge::{Bridge, Databases, VERSION};

/// A directory of its own under the system's temporary directory, removed
/// when dropped.
pub(super) struct Dir(pub(super) PathBuf);

impl Dir {
    pub(super) fn new(name: &str) -> Dir {
        let path = std::env::temp_dir().join(format!(
            "ncdb-bridge-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Dir(path)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `open`'s arguments of a page: the lock, the name and this version.
pub(super) fn page(name: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("lock", text(LOCK)),
        ("name", text(name)),
        ("version", text(VERSION)),
    ]
}

fn opened(databases: &Databases, name: &str) -> Bridge {
    let mut session = databases.session();
    ok(&mut session, "open", map(&page(name)));
    session
}

/// The error message of a call that must fail.
fn message(bridge: &mut Bridge, call: &str, args: Value) -> String {
    let answer = send(bridge, 9, call, args);
    let error = field(&answer, "error").unwrap_or_else(|| panic!("{call} succeeded: {answer:?}"));
    as_text(field(error, "message").expect("a message")).to_owned()
}

#[test]
fn a_session_opens_the_database_of_its_name_in_the_hosts_directory() {
    let dir = Dir::new("opens");
    let databases = Databases::with_key_files(&dir.0);
    let mut session = opened(&databases, "notes");
    assert!(dir.0.join("notes").is_dir(), "no database at <dir>/notes");
    assert_eq!(databases.open_names(), ["notes"]);
    let space = ok(&mut session, "spaces.create", map(&[]));
    assert!(matches!(space, Value::Text(_)), "{space:?}");
}

#[test]
fn a_session_of_another_sdk_version_is_refused_with_both_versions() {
    let dir = Dir::new("version");
    let databases = Databases::with_key_files(&dir.0);
    let mut args = page("notes");
    args[2] = ("version", text("0.0.1"));
    let mut session = databases.session();
    assert_eq!(code(&mut session, "open", map(&args)), "invalidValue");
    let said = message(&mut session, "open", map(&args));
    assert!(said.contains("0.0.1") && said.contains(VERSION), "{said}");
    args.pop();
    assert_eq!(code(&mut session, "open", map(&args)), "invalidValue");
    assert!(databases.open_names().is_empty());
}

#[test]
fn a_session_names_a_database_by_the_browsers_rule_and_never_a_place() {
    let dir = Dir::new("names");
    let databases = Databases::with_key_files(&dir.0);
    for name in ["", "../up", "a/b", "Upper", &"x".repeat(65)] {
        let mut session = databases.session();
        assert_eq!(
            code(&mut session, "open", map(&page(name))),
            "invalidValue",
            "{name:?}"
        );
    }
    let mut session = databases.session();
    let mut args = page("notes");
    args.push(("inMemory", Value::Bool(true)));
    assert_eq!(code(&mut session, "open", map(&args)), "invalidValue");
    let mut args = page("notes");
    args.push(("path", text("/tmp/elsewhere")));
    assert_eq!(code(&mut session, "open", map(&args)), "invalidValue");
    assert!(databases.open_names().is_empty());
}

#[test]
fn two_sessions_share_one_database_and_see_each_others_writes() {
    let dir = Dir::new("share");
    let databases = Databases::with_key_files(&dir.0);
    let mut first = opened(&databases, "notes");
    let mut second = opened(&databases, "notes");
    let events = second.events().expect("events once open");
    events.take();
    let space = ok(&mut first, "spaces.create", map(&[]));
    let written = ok(
        &mut first,
        "write",
        map(&[
            ("space", space.clone()),
            (
                "ops",
                Value::Array(vec![map(&[
                    ("op", text("create")),
                    ("collection", text("tasks")),
                    ("values", map(&[("title", text("shared"))])),
                ])]),
            ),
        ]),
    );
    let Some(Value::Array(ids)) = field(&written, "ids") else {
        panic!("{written:?}")
    };
    assert!(event(&events, "folded").is_some(), "no folded event");
    let object = ok(
        &mut second,
        "get",
        map(&[
            ("space", space),
            ("collection", text("tasks")),
            ("id", ids[0].clone()),
        ]),
    );
    let fields = field(&object, "fields").expect("fields");
    assert_eq!(field(fields, "title"), Some(&text("shared")));
    assert_eq!(databases.open_names(), ["notes"]);
}

#[test]
fn a_session_with_another_lock_is_refused_with_model_refused() {
    let dir = Dir::new("lock");
    let databases = Databases::with_key_files(&dir.0);
    let _first = opened(&databases, "notes");
    let mut args = page("notes");
    args[0] = ("lock", text(&LOCK.replacen('{', "{ ", 1)));
    let mut second = databases.session();
    assert_eq!(code(&mut second, "open", map(&args)), "modelRefused");
}

#[test]
fn a_session_with_another_relay_is_refused() {
    let dir = Dir::new("relay");
    let databases = Databases::with_key_files(&dir.0);
    let _first = opened(&databases, "notes");
    for relay in [text("ws://127.0.0.1:9/"), Value::Bool(true)] {
        let mut args = page("notes");
        args.push(("relay", relay.clone()));
        let mut second = databases.session();
        assert_eq!(
            code(&mut second, "open", map(&args)),
            "invalidValue",
            "{relay:?}"
        );
        assert!(message(&mut second, "open", map(&args)).contains("another relay"));
    }
}

#[test]
fn a_session_with_another_admission_is_refused() {
    let dir = Dir::new("admission");
    let databases = Databases::with_key_files(&dir.0);
    let _first = opened(&databases, "notes");
    let mut args = page("notes");
    args.push(("admission", Value::Bool(true)));
    let mut second = databases.session();
    assert_eq!(code(&mut second, "open", map(&args)), "invalidValue");
    assert!(message(&mut second, "open", map(&args)).contains("another admission"));
}

#[test]
fn a_session_that_joins_cannot_recover_the_open_database() {
    let dir = Dir::new("recover");
    let databases = Databases::with_key_files(&dir.0);
    let _first = opened(&databases, "notes");
    let mut args = page("notes");
    args.push(("recover", text("some words")));
    let mut second = databases.session();
    assert_eq!(code(&mut second, "open", map(&args)), "invalidValue");
}

#[test]
fn the_database_closes_when_its_last_session_ends() {
    let dir = Dir::new("close");
    let databases = Databases::with_key_files(&dir.0);
    let mut first = opened(&databases, "notes");
    let second = opened(&databases, "notes");
    let other = opened(&databases, "drafts");
    assert_eq!(databases.open_names(), ["drafts", "notes"]);
    assert_eq!(ok(&mut first, "close", map(&[])), Value::Null);
    assert_eq!(databases.open_names(), ["drafts", "notes"]);
    drop(second);
    assert_eq!(databases.open_names(), ["drafts"]);
    drop(other);
    assert!(databases.open_names().is_empty());
    // It opens again, with what it held.
    let mut again = opened(&databases, "notes");
    assert_eq!(
        code(
            &mut again,
            "spaces.get",
            map(&[("space", text(&"0".repeat(32)))])
        ),
        "notFound"
    );
}

#[test]
fn a_session_ended_by_the_page_gives_its_cursors_and_events_up() {
    let dir = Dir::new("events");
    let databases = Databases::with_key_files(&dir.0);
    let mut first = opened(&databases, "notes");
    let second = opened(&databases, "notes");
    let events = second.events().expect("events");
    drop(second);
    assert!(events.is_closed(), "the ended session's events still flow");
    let space = ok(&mut first, "spaces.create", map(&[]));
    assert!(matches!(space, Value::Text(_)));
}
