//! An index through a reference in the local view (RFC 0018, "An index
//! through a reference, with fields of the referenced object"): the
//! filings of an area whose project is active, by the project's priority,
//! with the project in another space. The view keeps the project's values
//! beside each filing in Derive, from both sides, and holds a row only
//! while its project resolves ("Which rows it holds", "How the view keeps
//! it").

mod support;

#[path = "support/member.rs"]
mod member;
#[path = "support/through.rs"]
mod through;
#[path = "support/view.rs"]
mod view_support;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::view::View;

use through::*;
use view_support::MemDb;

/// A member that holds projects 1 (active, 3), 2 (active, 9) and 3 (done,
/// 5) in the shared space, and their filings 11, 12 and 13 under area 7.
fn filed(db: &MemDb) -> Holder {
    filed_in(&db.0)
}

/// [`filed`], in the database at `path`.
fn filed_in(path: &std::path::Path) -> Holder {
    let mut holder = Holder::open(path, &lock());
    let mut projects = holder.project(1, "active", 3);
    projects.extend(holder.project(2, "active", 9));
    projects.extend(holder.project(3, "done", 5));
    holder.write(SHARED, projects);
    let mut filings = Vec::new();
    for n in 1..=3 {
        filings.extend(holder.filing(10 + n, to(SHARED, n), to(PRIVATE, 7)));
    }
    holder.write(PRIVATE, filings);
    holder
}

#[test]
fn a_page_holds_the_filings_of_an_area_by_a_field_of_their_project() {
    let db = MemDb::new();
    let holder = filed(&db);
    assert_eq!(holder.page(7, "active"), vec![12, 11]);
    assert_eq!(holder.page(7, "done"), vec![13]);
    assert_eq!(holder.page(8, "active"), Vec::<u8>::new());
}

#[test]
fn a_change_to_the_project_reorders_the_filings_and_touches_them() {
    let db = MemDb::new();
    let mut holder = filed(&db);
    holder.view.take_touched(PRIVATE);
    let change = holder.set_project(1, "active", 20);
    holder.write(SHARED, change);
    assert_eq!(holder.page(7, "active"), vec![11, 12]);
    let touched = holder.view.take_touched(PRIVATE);
    assert_eq!(touched, vec![(FILINGS.to_owned(), id(11))]);
    let change = holder.set_project(2, "done", 9);
    holder.write(SHARED, change);
    assert_eq!(holder.page(7, "active"), vec![11]);
    assert_eq!(holder.page(7, "done"), vec![12, 13]);
}

#[test]
fn a_filing_whose_project_does_not_resolve_is_in_no_page() {
    let db = MemDb::new();
    let mut holder = filed(&db);
    // A project in a space the member holds no copy of, and an area where
    // a project should be.
    let mut filings = holder.filing(14, to(ELSEWHERE, 4), to(PRIVATE, 7));
    filings.extend(holder.filing(15, to(PRIVATE, 7), to(PRIVATE, 7)));
    let area = vec![ncdb_core::field_op::create(id(7), "areas")];
    holder.write(PRIVATE, area);
    holder.write(PRIVATE, filings);
    assert_eq!(holder.page(7, "active"), vec![12, 11]);
    // A deleted project leaves; restored, it comes back with no write to
    // the filing.
    let delete = holder.delete(2, "projects", true);
    holder.write(SHARED, delete);
    assert_eq!(holder.page(7, "active"), vec![11]);
    let restore = holder.delete(2, "projects", false);
    holder.write(SHARED, restore);
    assert_eq!(holder.page(7, "active"), vec![12, 11]);
    // A deleted filing leaves too.
    let delete = holder.delete(11, FILINGS, true);
    holder.write(PRIVATE, delete);
    assert_eq!(holder.page(7, "active"), vec![12]);
}

#[test]
fn the_index_is_the_same_in_any_order_of_arrival() {
    let first = MemDb::new();
    let projects_first = filed(&first);
    let second = MemDb::new();
    let mut filings_first = Holder::open(&second.0, &lock());
    let mut filings = Vec::new();
    for n in 1..=3 {
        filings.extend(filings_first.filing(10 + n, to(SHARED, n), to(PRIVATE, 7)));
    }
    filings_first.write(PRIVATE, filings);
    assert_eq!(filings_first.page(7, "active"), Vec::<u8>::new());
    let mut projects = filings_first.project(1, "active", 3);
    projects.extend(filings_first.project(2, "active", 9));
    projects.extend(filings_first.project(3, "done", 5));
    filings_first.write(SHARED, projects);
    for state in ["active", "done"] {
        assert_eq!(
            filings_first.page(7, state),
            projects_first.page(7, state),
            "{state}"
        );
    }
}

#[test]
fn a_moved_project_is_read_where_its_trace_leads() {
    let db = MemDb::new();
    let mut holder = filed(&db);
    let moved = holder.move_to(1, NEW);
    holder.write(SHARED, moved);
    assert_eq!(holder.page(7, "active"), vec![12]);
    let arrived = holder.arrived(1, SHARED, "active", 30);
    holder.write(NEW, arrived);
    assert_eq!(holder.page(7, "active"), vec![11, 12]);
    holder.view.take_touched(PRIVATE);
    let change = holder.set_project(1, "active", 1);
    holder.write(NEW, change);
    assert_eq!(holder.page(7, "active"), vec![12, 11]);
    assert_eq!(
        holder.view.take_touched(PRIVATE),
        vec![(FILINGS.to_owned(), id(11))]
    );
    let targets = holder
        .view
        .through_targets(FILINGS, ACTIVE, PRIVATE, id(11))
        .unwrap();
    assert_eq!(targets, vec![("project".to_owned(), NEW, id(1))]);
}

#[test]
fn the_index_names_where_each_reference_resolves() {
    let db = MemDb::new();
    let holder = filed(&db);
    let targets = holder
        .view
        .through_targets(FILINGS, ACTIVE, PRIVATE, id(12))
        .unwrap();
    assert_eq!(targets, vec![("project".to_owned(), SHARED, id(2))]);
}

#[test]
fn a_page_walks_the_through_index_without_a_sort() {
    let db = MemDb::new();
    let holder = filed(&db);
    for plan in holder.view.plans(FILINGS, ACTIVE).unwrap() {
        assert!(
            plan.contains("USING INDEX ix_projectAreas_active")
                || plan.contains("USING COVERING INDEX ix_projectAreas_active"),
            "{plan}"
        );
        assert!(!plan.contains("TEMP B-TREE"), "{plan}");
    }
}

#[test]
fn a_through_index_added_to_a_view_is_filled_from_what_it_holds() {
    // A file, so that the view can be closed and opened again.
    let db = view_support::TempDb::new("through-added");
    {
        let mut holder = Holder::open(&db.0, &lock_with(""));
        let mut projects = holder.project(1, "active", 3);
        projects.extend(holder.project(2, "active", 9));
        holder.write(SHARED, projects);
        let mut filings = holder.filing(11, to(SHARED, 1), to(PRIVATE, 7));
        filings.extend(holder.filing(12, to(SHARED, 2), to(PRIVATE, 7)));
        holder.write(PRIVATE, filings);
    }
    let view = View::open(&db.0, &lock()).unwrap();
    let page = view
        .page(
            FILINGS,
            ACTIVE,
            &[
                to(PRIVATE, 7),
                ncdb_core::cbor::Value::Text("active".into()),
            ],
            None,
            10,
        )
        .unwrap();
    let rows: Vec<u8> = page.rows.iter().map(|(_, o)| o.0[0]).collect();
    assert_eq!(rows, vec![12, 11]);
}

#[test]
fn a_rebuild_fills_the_through_columns_again() {
    let db = view_support::TempDb::new("through-rebuild");
    {
        let holder = filed_in(&db.0);
        assert_eq!(holder.page(7, "active"), vec![12, 11]);
    }
    // The index orders by priority ascending now: a changed index, so the
    // view folds the log again.
    let changed = lock_with(&ACTIVE_INDEX.replace(
        r#""direction": "desc", "field": "project.priority""#,
        r#""direction": "asc", "field": "project.priority""#,
    ));
    let mut view = View::open_with(&db.0, &changed, |_| {
        let mut control = member::Control::default();
        control.keys.insert(1);
        control
    })
    .unwrap();
    while view.rebuild_step(1000).unwrap().is_some() {}
    let page = view
        .page(
            FILINGS,
            ACTIVE,
            &[
                to(PRIVATE, 7),
                ncdb_core::cbor::Value::Text("active".into()),
            ],
            None,
            10,
        )
        .unwrap();
    let rows: Vec<u8> = page.rows.iter().map(|(_, o)| o.0[0]).collect();
    assert_eq!(rows, vec![11, 12]);
}
