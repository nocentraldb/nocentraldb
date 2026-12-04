//! The relay asks of a database that several native sessions share (RFC
//! 0020, "One database per name, shared by the windows"): the first
//! session that gave a relay function gets them, and when it ends, the next
//! one does.

use std::time::{Duration, Instant};

use ncdb_core::cbor::{self, Value};

use super::shared::{Dir, page};
use super::{field, map, ok, text};
use crate::bridge::{Bridge, Databases};
use crate::sync::tests::support::LocalRelay;

fn with_relay_function(databases: &Databases) -> Bridge {
    let mut session = databases.session();
    let mut args = page("notes");
    args.push(("relay", Value::Bool(true)));
    ok(&mut session, "open", map(&args));
    session
}

/// The relay asks among the events of `session` taken now.
fn relay_asks(session: &Bridge) -> Vec<Value> {
    session
        .events()
        .expect("an open database")
        .take()
        .iter()
        .map(|bytes| cbor::decode(bytes).unwrap())
        .filter(|event| field(event, "event") == Some(&text("relay")))
        .collect()
}

#[test]
fn the_first_session_with_a_relay_function_gets_the_asks_and_the_next_one_after_it_ends() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let relay = runtime.block_on(LocalRelay::start());
    let dir = Dir::new("relay-asks");
    let databases = Databases::with_key_files(&dir.0);
    let first = with_relay_function(&databases);
    let mut second = with_relay_function(&databases);

    let start = Instant::now();
    loop {
        assert!(start.elapsed() < Duration::from_secs(20), "no ask in time");
        assert!(
            relay_asks(&second).is_empty(),
            "the second session was asked first"
        );
        if !relay_asks(&first).is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // The first session ends without answering: its ask is declined, and
    // the second session gets the next one.
    drop(first);
    let start = Instant::now();
    loop {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "the second session was never asked"
        );
        if let Some(ask) = relay_asks(&second).into_iter().next() {
            let request = field(&ask, "request").expect("a request").clone();
            let answered = ok(
                &mut second,
                "relay.answer",
                map(&[("request", request), ("relay", text(&relay.url()))]),
            );
            assert_eq!(answered, Value::Null);
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_tauri_page_opens_its_database_with_reconnects_at_most_5_s_apart() {
    let dir = Dir::new("page-cap");
    let databases = Databases::with_key_files(&dir.0);
    let mut session = databases.session();
    let mut args = page("notes");
    args.push(("relay", text("ws://127.0.0.1:9")));
    ok(&mut session, "open", map(&args));
    let db = session.db.as_ref().expect("an open database");
    let longest = crate::db::lock(&db.inner)
        .sync
        .as_ref()
        .map(|sync| sync.longest);
    assert_eq!(longest, Some(std::time::Duration::from_secs(5)));
}
