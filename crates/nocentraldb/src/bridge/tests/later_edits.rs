//! What moved out of a space, through the bridge (NOC-476; RFC 0016, "Later
//! edits", "Two moves at once"; the TypeScript shapes the owner decided on
//! NOC-645, Carsten, 2026-11-29): `space.moves.laterEdits`,
//! `space.moves.carryOver` and `space.moves.conflicts`. A later edit needs
//! a second member that edits offline, so the dispatch is tested here on
//! one database, and each later edit's form against the encoding itself;
//! scripts/sdk-browser/move.e2e.test.mjs carries a real one over.

use ncdb_core::cbor::Value;

use super::{Bridge, code, field, map, ok, opened, text, write_one};
use crate::bridge::moves::{later_edits_of, names};
use crate::id::{ChangeId, ObjectId, SpaceId};
use crate::moves::{Edit, LaterEdit, LaterEdits};
use crate::value::{Reference, Value as Field};

const OBJECT: &str = "11111111111111111111111111111111";
const SPACE: &str = "22222222222222222222222222222222";
const CHANGE: &str = "3333333333333333333333333333333333333333333333333333333333333333";

fn later(edit: Edit, position: u64) -> LaterEdit {
    LaterEdit {
        object: OBJECT.parse().unwrap(),
        collection: "tasks".into(),
        change: CHANGE.parse().unwrap(),
        position,
        edit,
    }
}

fn moved_space(bridge: &mut Bridge) -> Value {
    let old = ok(bridge, "spaces.create", map(&[]));
    let new = ok(bridge, "spaces.create", map(&[]));
    let written = write_one(
        bridge,
        &old,
        map(&[
            ("op", text("create")),
            ("collection", text("tasks")),
            ("values", map(&[("title", text("A"))])),
        ]),
    );
    let Some(Value::Array(ids)) = field(&written, "ids") else {
        panic!("{written:?}")
    };
    let object = map(&[
        ("space", old.clone()),
        ("collection", text("tasks")),
        ("id", ids[0].clone()),
    ]);
    ok(
        bridge,
        "space.move",
        map(&[
            ("space", old.clone()),
            ("objects", Value::Array(vec![object])),
            ("destination", new),
        ]),
    );
    old
}

#[test]
fn each_later_edit_is_named_by_its_id_change_and_position_and_flat_on_its_kind() {
    let moved_to: SpaceId = SPACE.parse().unwrap();
    let target: ObjectId = OBJECT.parse().unwrap();
    let edits = vec![
        later(
            Edit::Set {
                field: "title".into(),
                value: Field::from("offline"),
            },
            0,
        ),
        later(
            Edit::Set {
                field: "customer".into(),
                value: Field::from(Reference::new(moved_to, target)),
            },
            1,
        ),
        later(
            Edit::Set {
                field: "title".into(),
                value: Field::clear(),
            },
            2,
        ),
        later(
            Edit::Add {
                field: "tags".into(),
                elements: vec![Field::from("x")],
            },
            3,
        ),
        later(
            Edit::Remove {
                field: "tags".into(),
                elements: vec![Field::from("y")],
            },
            4,
        ),
        later(Edit::Delete, 5),
        later(Edit::Restore, 6),
        later(Edit::Other, 7),
    ];
    let encoded = later_edits_of(
        &[LaterEdits {
            id: target,
            moved_to,
            edits,
        }],
        &crate::bridge::files::Issued::default(),
    );

    let Value::Array(objects) = &encoded else {
        panic!("{encoded:?}")
    };
    let [object] = &objects[..] else {
        panic!("{encoded:?}")
    };
    assert_eq!(field(object, "id"), Some(&text(OBJECT)));
    assert_eq!(field(object, "space"), Some(&text(SPACE)));
    let Some(Value::Array(edits)) = field(object, "edits") else {
        panic!("{object:?}")
    };
    let name = |position: u64| {
        vec![
            ("id", text(OBJECT)),
            ("collection", text("tasks")),
            ("change", text(CHANGE)),
            ("position", Value::Unsigned(position)),
        ]
    };
    let with = |position: u64, rest: &[(&str, Value)]| {
        let mut entries = name(position);
        entries.extend(rest.iter().cloned());
        map(&entries)
    };
    let reference = map(&[("space", text(SPACE)), ("id", text(OBJECT))]);
    assert_eq!(
        edits,
        &vec![
            with(
                0,
                &[
                    ("kind", text("set")),
                    ("field", text("title")),
                    ("value", text("offline")),
                ]
            ),
            with(
                1,
                &[
                    ("kind", text("set")),
                    ("field", text("customer")),
                    ("value", reference),
                ]
            ),
            with(
                2,
                &[
                    ("kind", text("set")),
                    ("field", text("title")),
                    ("value", Value::Null),
                ]
            ),
            with(
                3,
                &[
                    ("kind", text("add")),
                    ("field", text("tags")),
                    ("elements", Value::Array(vec![text("x")])),
                ]
            ),
            with(
                4,
                &[
                    ("kind", text("remove")),
                    ("field", text("tags")),
                    ("elements", Value::Array(vec![text("y")])),
                ]
            ),
            with(5, &[("kind", text("delete"))]),
            with(6, &[("kind", text("restore"))]),
            with(7, &[("kind", text("other"))]),
        ]
    );
}

#[test]
fn carry_over_takes_each_edit_only_by_its_id_change_and_position() {
    let args = map(&[(
        "edits",
        Value::Array(vec![map(&[
            ("id", text(OBJECT)),
            ("change", text(CHANGE)),
            ("position", Value::Unsigned(4)),
            // Whatever else the app sends is no part of the name.
            ("kind", text("set")),
            ("value", text("changed")),
        ])]),
    )]);
    let named = names(&args).ok().expect("names");
    let [edit] = &named[..] else {
        panic!("{named:?}")
    };
    assert_eq!(edit.object, OBJECT.parse::<ObjectId>().unwrap());
    assert_eq!(edit.change, CHANGE.parse::<ChangeId>().unwrap());
    assert_eq!(edit.position, 4);
    assert_eq!(edit.edit, Edit::Other);
}

#[test]
fn a_space_with_no_later_edit_or_two_moves_at_once_lists_none() {
    let mut bridge = opened();
    let old = moved_space(&mut bridge);
    let space = map(&[("space", old)]);

    assert_eq!(
        ok(&mut bridge, "space.moves.laterEdits", space.clone()),
        Value::Array(Vec::new())
    );
    assert_eq!(
        ok(&mut bridge, "space.moves.conflicts", space),
        Value::Array(Vec::new())
    );
}

#[test]
fn carry_over_of_an_edit_that_is_no_later_edit_is_refused_with_invalid_value() {
    let mut bridge = opened();
    let old = moved_space(&mut bridge);
    let forged = map(&[
        ("id", text(OBJECT)),
        ("change", text(CHANGE)),
        ("position", Value::Unsigned(0)),
    ]);
    let refused = code(
        &mut bridge,
        "space.moves.carryOver",
        map(&[("space", old), ("edits", Value::Array(vec![forged]))]),
    );
    assert_eq!(refused, "invalidValue");
}

#[test]
fn carry_over_without_a_list_of_edits_is_refused_with_invalid_value() {
    let mut bridge = opened();
    let old = moved_space(&mut bridge);
    let refused = code(
        &mut bridge,
        "space.moves.carryOver",
        map(&[("space", old), ("edits", text("all"))]),
    );
    assert_eq!(refused, "invalidValue");
}
