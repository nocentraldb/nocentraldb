//! A recovery code on a database that waits to be paired, through the
//! bridge the TypeScript SDK calls (Carsten, 2026-11-30, NOC-710): a page
//! that opened `name` with `pairing` closes it and opens `name` again with
//! `recover`, and `open` answers `"recovered"`, under a new member.

use ncdb_core::cbor::Value;

use super::shared::{Dir, page};
use super::{LOCK, field, map, ok, text};
use crate::bridge::{Bridge, Databases};

/// The words of a new account's recovery code, joined by spaces.
fn words(bridge: &mut Bridge) -> String {
    let code = ok(bridge, "account.recoveryCode", map(&[]));
    let Some(Value::Array(words)) = field(&code, "words") else {
        panic!("a new account has its code");
    };
    let words: Vec<&str> = words
        .iter()
        .map(|word| match word {
            Value::Text(word) => word.as_str(),
            _ => panic!("a word is text"),
        })
        .collect();
    words.join(" ")
}

fn member(bridge: &mut Bridge) -> Value {
    field(&ok(bridge, "invitation", map(&[])), "member")
        .expect("the invitation names its member")
        .clone()
}

#[test]
fn a_database_waiting_to_be_paired_opens_again_with_recover_and_answers_recovered() {
    let mut laptop = Bridge::new();
    let laptop_open = [("lock", text(LOCK)), ("inMemory", Value::Bool(true))];
    ok(&mut laptop, "open", map(&laptop_open));
    let words = words(&mut laptop);
    let dir = Dir::new("recover-waiting");
    let databases = Databases::with_key_files(&dir.0);

    let mut args = page("phone");
    args.push(("pairing", Value::Bool(true)));
    let mut waiting = databases.session();
    let opened = ok(&mut waiting, "open", map(&args));
    assert_eq!(field(&opened, "origin"), Some(&Value::Null));
    let drawn = member(&mut waiting);
    ok(&mut waiting, "close", map(&[]));
    drop(waiting);

    let mut args = page("phone");
    args.push(("recover", text(&words)));
    let mut phone = databases.session();
    let opened = ok(&mut phone, "open", map(&args));

    assert_eq!(field(&opened, "origin"), Some(&text("recovered")));
    assert_ne!(member(&mut phone), drawn);
    let recovered = ok(&mut phone, "account.recovered", map(&[]));
    assert_eq!(field(&recovered, "code"), Some(&text("accountRecovered")));
}
