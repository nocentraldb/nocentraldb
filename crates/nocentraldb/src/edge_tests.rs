//! What the create of an edge that exists writes (RFC 0018, "Unique
//! per pair"): no create, only the fields that differ from what the copy
//! reads, and a restore when the copy holds it deleted. A second create of
//! one edge in one write writes one create.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::change::Operation;

use crate::id::ObjectId;
use crate::object::Object;
use crate::space::Space;
use crate::tx::Transaction;
use crate::value::{Reference, Value};
use crate::{Db, OpenOptions};

const LOCK: &str = include_str!("../tests/model/model.lock.json");

/// Polls `future`, which must not wait.
fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("an SDK call waited"),
    }
}

/// A space with a project and an area, and the edge's ends.
fn space() -> (Db, Space, [(&'static str, Value); 2]) {
    let db = now(Db::open(OpenOptions::new(LOCK).in_memory())).unwrap();
    let space = now(db.spaces().create()).unwrap();
    let made = |collection: &str| {
        let id = now(space.create(collection, [("name", Value::from("n"))]))
            .unwrap()
            .ids[0];
        Value::from(Reference::new(space.id(), id))
    };
    let ends = [("project", made("projects")), ("area", made("areas"))];
    (db, space, ends)
}

/// The operations of a write that `record` records, as `Space::write`
/// would write them: each as its field and operation number.
fn operations(
    db: &Db,
    space: &Space,
    record: impl FnOnce(&mut Transaction<'_>),
) -> Vec<(Option<String>, u64)> {
    let model = db.lock().model.clone();
    let mut tx = Transaction::new(&model).in_space(space.id().0);
    record(&mut tx);
    let inner = db.lock();
    tx.edges_again(|c, id| Object::read(&inner, space.id().0, c, id))
        .unwrap();
    let held = Default::default();
    let mut persons = crate::personal::Persons::new(&held);
    let (operations, _) = tx
        .operations(
            &inner.view,
            space.id().0,
            inner.member.key().id(),
            &mut persons,
            &inner.vocabularies,
        )
        .unwrap();
    operations
        .iter()
        .map(|op: &Operation| (op.field.clone(), op.op))
        .collect()
}

fn create(tx: &mut Transaction<'_>, ends: &[(&'static str, Value); 2], note: &str) -> ObjectId {
    let [project, area] = ends.clone();
    tx.create("projectAreas", [project, area, ("note", Value::from(note))])
        .unwrap()
}

#[test]
fn creating_an_edge_again_writes_no_create_and_only_the_fields_that_differ() {
    let (db, space, ends) = space();
    now(space.write(|tx| {
        create(tx, &ends, "same");
        Ok(())
    }))
    .unwrap();
    let same = operations(&db, &space, |tx| {
        create(tx, &ends, "same");
    });
    assert_eq!(same, vec![], "nothing differs, nothing is written");
    let other = operations(&db, &space, |tx| {
        create(tx, &ends, "other");
    });
    assert_eq!(
        other
            .iter()
            .map(|(field, _)| field.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("note")],
        "only the note, and no create"
    );
}

#[test]
fn creating_a_deleted_edge_again_writes_a_restore_and_no_create() {
    let (db, space, ends) = space();
    let id = now(space.create("projectAreas", ends.clone())).unwrap().ids[0];
    now(space.delete("projectAreas", id)).unwrap();
    let written = operations(&db, &space, |tx| {
        let [project, area] = ends.clone();
        tx.create("projectAreas", [project, area]).unwrap();
    });
    assert_eq!(written, vec![(None, 4)], "one delete (4) that restores");
}

#[test]
fn two_creates_of_one_edge_in_one_write_write_one_create() {
    let (db, space, ends) = space();
    let written = operations(&db, &space, |tx| {
        let first = create(tx, &ends, "a");
        let second = create(tx, &ends, "b");
        assert_eq!(first, second);
    });
    let creates = written
        .iter()
        .filter(|(field, op)| field.is_none() && *op == 0);
    assert_eq!(creates.count(), 1);
}
