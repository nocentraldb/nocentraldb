//! An index through a reference in the Rust SDK (RFC 0018, "An index
//! through a reference, with fields of the referenced object"): a query
//! pages the filings of an area by their project's name, with the project
//! in another space, and a change to the project reaches the subscriptions
//! of the filings' space ("Subscriptions").

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use crate::id::ObjectId;
use crate::space::Space;
use crate::subscribe::Origin;
use crate::value::{Reference, Value};
use crate::{Db, OpenOptions};

const LOCK: &str = include_str!("../tests/model/model.lock.json");

/// The test lock with the filings' index `byProjectName`: the filings of
/// an area by their project's name.
pub(crate) fn through_lock() -> String {
    let end = "\"byProject\": {\n          \"equal\": 1,\n          \"fields\": [{ \"direction\": \"asc\", \"field\": \"project\" }],\n          \"since\": 4\n        }";
    assert!(LOCK.contains(end), "the test lock's end index");
    LOCK.replace(
        end,
        &format!(
            r#"{end},
        "byProjectName": {{ "equal": 1, "fields": [{{ "direction": "asc", "field": "area" }}, {{ "direction": "asc", "field": "project.name" }}], "since": 4 }}"#
        ),
    )
}

fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("an SDK call waited"),
    }
}

fn made(space: &Space, collection: &str, name: &str) -> ObjectId {
    now(space.create(collection, [("name", Value::from(name))]))
        .unwrap()
        .ids[0]
}

/// The ids of a page of `byProjectName` for `area`.
fn page(db: &Db, area: &Value) -> Vec<ObjectId> {
    let query = db
        .index("projectAreas", "byProjectName")
        .unwrap()
        .where_eq([area.clone()]);
    now(db.find(query))
        .unwrap()
        .items
        .iter()
        .map(|item| item.id())
        .collect()
}

#[test]
fn a_change_to_a_project_reorders_the_filings_and_reaches_their_space() {
    let db = now(Db::open(OpenOptions::new(&through_lock()).in_memory())).unwrap();
    let team = now(db.spaces().create()).unwrap();
    let private = now(db.spaces().create()).unwrap();
    let first = made(&team, "projects", "b");
    let second = made(&team, "projects", "a");
    let area = Value::from(Reference::new(
        private.id(),
        made(&private, "areas", "home"),
    ));
    let file = |project: ObjectId| {
        now(private.create(
            "projectAreas",
            [
                ("project", Value::from(Reference::new(team.id(), project))),
                ("area", area.clone()),
            ],
        ))
        .unwrap()
        .ids[0]
    };
    let (filed_first, filed_second) = (file(first), file(second));
    assert_eq!(page(&db, &area), vec![filed_second, filed_first]);

    let feed = db.folds();
    now(team.update("projects", second, [("name", Value::from("c"))])).unwrap();
    assert_eq!(page(&db, &area), vec![filed_first, filed_second]);
    let folds = feed.take();
    let private_fold = folds
        .iter()
        .find(|fold| fold.space == private.id())
        .unwrap_or_else(|| panic!("a fold of the filings' space: {folds:?}"));
    assert_eq!(private_fold.changes.len(), 1, "{folds:?}");
    assert_eq!(private_fold.changes[0].collection, "projectAreas");
    assert_eq!(private_fold.changes[0].ids, vec![filed_second]);
    assert_eq!(private_fold.changes[0].origin, Origin::Local);
}

// The targets of a page through a reference (RFC 0018, "The form"; NOC-643):
// each object of the page names the target of each reference the index
// reads through with `Object::target`, as a read of it in its own space;
// an object read any other way names none.
#[test]
fn an_object_of_a_page_through_a_reference_names_its_targets() {
    let db = now(Db::open(OpenOptions::new(&through_lock()).in_memory())).unwrap();
    let team = now(db.spaces().create()).unwrap();
    let private = now(db.spaces().create()).unwrap();
    let project = made(&team, "projects", "garden");
    let area = Value::from(Reference::new(
        private.id(),
        made(&private, "areas", "home"),
    ));
    let filing = now(private.create(
        "projectAreas",
        [
            ("project", Value::from(Reference::new(team.id(), project))),
            ("area", area.clone()),
        ],
    ))
    .unwrap()
    .ids[0];

    let query = db
        .index("projectAreas", "byProjectName")
        .unwrap()
        .where_eq([area.clone()]);
    let page = now(db.find(query)).unwrap();
    let item = &page.items[0];
    let target = item.target("project").expect("the filing's project");
    assert_eq!(target.id(), project);
    assert_eq!(target.space(), team.id());
    assert_eq!(target.get::<&str>("name").unwrap(), Some("garden"));
    assert!(item.target("area").is_none(), "the index reads no area");

    // The same filing read by id, or through its end index, names none.
    let read = now(private.get("projectAreas", filing)).unwrap().unwrap();
    assert!(read.target("project").is_none());
    let by_area = db.index("projectAreas", "byArea").unwrap().where_eq([area]);
    let page = now(db.find(by_area)).unwrap();
    assert!(page.items[0].target("project").is_none());
}
