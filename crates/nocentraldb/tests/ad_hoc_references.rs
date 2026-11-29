//! References in an ad-hoc copy (Carsten, 2026-11-29, NOC-676 C, which
//! replaces NOC-619 A; RFC 0009, "Sub-agents and ad-hoc spaces"): a
//! reference among objects copied in one call names the copy in the ad-hoc
//! space, as a move writes references among the objects it moves with the
//! new space (RFC 0018, "When the source or the target moves"). A reference
//! to an object that was not copied is cleared and counted in
//! `cleared_links`, as a link is, so that no id of a space the sub-agent
//! was not given reaches it.

mod support;

use nocentraldb::{AdHoc, Db, Object, ObjectId, OpenOptions, Reference, Space, Value};
use support::{LOCK, now};

fn open() -> Db {
    now(Db::open(OpenOptions::new(LOCK).in_memory())).unwrap()
}

fn read(space: &Space, collection: &str, id: ObjectId) -> Object {
    now(space.get(collection, id)).unwrap().unwrap()
}

fn ad_hoc(copy: Vec<Object>) -> AdHoc {
    AdHoc {
        copy,
        ..AdHoc::default()
    }
}

/// A project in `target`, and a task in `space` whose `customer`
/// references it.
fn project_and_referencing_task(space: &Space, target: &Space) -> (ObjectId, ObjectId) {
    let project = now(target.create("projects", [("name", Value::from("Launch"))]))
        .unwrap()
        .ids[0];
    let task = now(space.create(
        "tasks",
        [(
            "customer",
            Value::from(Reference::new(target.id(), project)),
        )],
    ))
    .unwrap()
    .ids[0];
    (project, task)
}

fn customer(space: &Space, task: ObjectId) -> Option<Reference> {
    read(space, "tasks", task)
        .get::<Reference>("customer")
        .unwrap()
}

#[test]
fn a_reference_among_objects_copied_together_names_the_copy() {
    let db = open();
    let project = now(db.spaces().create()).unwrap();
    let (p, t) = project_and_referencing_task(&project, &project);

    let created = now(db.spaces().create_ad_hoc(ad_hoc(vec![
        read(&project, "tasks", t),
        read(&project, "projects", p),
    ])))
    .unwrap();

    assert_eq!(created.cleared_links, 0);
    let [(_, copy_t), (_, copy_p)] = created.copies[..] else {
        panic!("two copies: {:?}", created.copies);
    };
    assert_eq!(
        customer(&created.space, copy_t),
        Some(Reference::new(created.space.id(), copy_p))
    );
}

#[test]
fn a_reference_into_another_space_names_the_copy_when_its_target_is_copied_too() {
    let db = open();
    let tasks = now(db.spaces().create()).unwrap();
    let projects = now(db.spaces().create()).unwrap();
    let (p, t) = project_and_referencing_task(&tasks, &projects);

    let created = now(db.spaces().create_ad_hoc(ad_hoc(vec![
        read(&tasks, "tasks", t),
        read(&projects, "projects", p),
    ])))
    .unwrap();

    let [(_, copy_t), (_, copy_p)] = created.copies[..] else {
        panic!("two copies: {:?}", created.copies);
    };
    assert_eq!(
        customer(&created.space, copy_t),
        Some(Reference::new(created.space.id(), copy_p))
    );
}

#[test]
fn a_reference_to_an_object_not_copied_is_cleared_and_counted() {
    let db = open();
    let project = now(db.spaces().create()).unwrap();
    let (_, t) = project_and_referencing_task(&project, &project);

    let created = now(db
        .spaces()
        .create_ad_hoc(ad_hoc(vec![read(&project, "tasks", t)])))
    .unwrap();

    assert_eq!(created.cleared_links, 1);
    assert_eq!(customer(&created.space, created.copies[0].1), None);
}
