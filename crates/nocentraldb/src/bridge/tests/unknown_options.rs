//! The TypeScript SDK reads a choice option its lock does not list as
//! `nc.Unknown`, `{ unknown: rawValue }` (RFC 0005, "Types for the app";
//! RFC 0009, "Get by id"; NOC-940), in a choice and in a set of choices.

use ncdb_core::cbor::Value;

use super::{field, map, text};
use crate::unknown_option_tests::{now, older_lock_over_shipped};

#[test]
fn a_read_gives_an_option_the_lock_does_not_list_as_unknown() {
    let (_dir, db, space, id) = older_lock_over_shipped();
    let space = now(db.spaces().get(space)).unwrap();
    let object = now(space.get("tasks", id)).unwrap().unwrap();

    let read = super::super::values::read(&object, &super::super::files::Issued::default());
    let fields = field(&read, "fields").expect("its fields");

    let unknown = map(&[("unknown", text("shipped"))]);
    assert_eq!(field(fields, "status"), Some(&unknown));
    assert_eq!(
        field(fields, "labels"),
        Some(&Value::Array(vec![text("bug"), unknown]))
    );
    assert_eq!(field(fields, "title"), Some(&text("from the newer lock")));
}
