//! An edge collection in the lock (RFC 0018, "The form"): a collection
//! with the key `edge`, its two end names in order. Each end is a reference
//! field with an index `by` and the end's name, and a later lock may not
//! turn a collection into an edge, an edge back into a collection, or change
//! its ends, since its ids would no longer follow from its ends ("Unique per
//! pair").

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::model_lock::{Draft, ModelId, ModelLock, Refusal, build};

/// The RFC's `projectAreas` with `edge` as written here (`None` leaves the
/// key out), and `extra` appended to its fields and its indexes.
fn schema(edge: Option<&str>, fields: &str, indexes: &str) -> Draft {
    let edge = edge.map_or(String::new(), |ends| format!(r#""edge": {ends}, "#));
    let text = format!(
        r#"{{
  "collections": {{
    "areas": {{ "fields": {{ "name": {{ "rule": 1, "type": "ncdb/string" }} }} }},
    "projects": {{ "fields": {{ "name": {{ "rule": 1, "type": "ncdb/string" }} }} }},
    "projectAreas": {{
      {edge}"fields": {{
        "area": {{ "rule": 1, "targets": ["areas"], "type": "ncdb/ref" }},
        "project": {{ "rule": 1, "targets": ["projects"], "type": "ncdb/ref" }}{fields}
      }},
      "indexes": {{
        "byArea": {{ "equal": 1, "fields": [{{ "direction": "asc", "field": "area" }}] }},
        "byProject": {{ "equal": 1, "fields": [{{ "direction": "asc", "field": "project" }}] }}{indexes}
      }}
    }}
  }},
  "plugins": {{}}
}}"#
    );
    Draft::from_json(&text).expect("the schema reads")
}

const ENDS: Option<&str> = Some(r#"["project", "area"]"#);

fn id() -> ModelId {
    ModelId([7; 16])
}

fn first(draft: &Draft) -> Result<ModelLock, Vec<Refusal>> {
    build(draft, None, id).map(|built| built.lock)
}

#[test]
fn the_lock_writes_an_edge_with_its_ends_in_order() {
    let lock = first(&schema(ENDS, "", "")).expect("the first build");
    let collection = lock.collection("projectAreas").unwrap();
    assert_eq!(
        collection.edge,
        Some(["project".to_owned(), "area".to_owned()])
    );
    let json = lock.to_canonical_json();
    assert!(
        json.contains(r#""edge": ["project", "area"],"#),
        "the lock writes the key edge: {json}"
    );
    assert_eq!(ModelLock::from_json(&json).unwrap(), lock);
}

#[test]
fn a_collection_without_the_key_is_no_edge() {
    let lock = first(&schema(None, "", "")).expect("the first build");
    assert_eq!(lock.collection("projectAreas").unwrap().edge, None);
    assert!(!lock.to_canonical_json().contains("\"edge\""));
}

#[test]
fn the_ends_are_part_of_the_model_hash() {
    let edge = first(&schema(ENDS, "", "")).unwrap();
    let plain = first(&schema(None, "", "")).unwrap();
    assert_ne!(edge.model.hash, plain.model.hash);
}

#[test]
fn an_edge_takes_exactly_two_ends() {
    for ends in [r#"["project"]"#, r#"["project", "area", "name"]"#, r#"[]"#] {
        let text = format!(
            r#"{{ "collections": {{ "e": {{ "edge": {ends}, "fields": {{}} }} }}, "plugins": {{}} }}"#
        );
        assert!(Draft::from_json(&text).is_err(), "{ends} is refused");
    }
}

#[test]
fn an_end_must_be_a_reference_field_of_the_edge() {
    let refusals = first(&schema(Some(r#"["project", "note"]"#), "", "")).unwrap_err();
    assert!(refusals.contains(&Refusal::EdgeEndNotReference {
        collection: "projectAreas".into(),
        end: "note".into(),
        type_id: None,
    }));
    let refusals = first(&schema(
        Some(r#"["project", "note"]"#),
        r#", "note": { "rule": 1, "type": "ncdb/string" }"#,
        r#", "byNote": { "equal": 1, "fields": [{ "direction": "asc", "field": "note" }] }"#,
    ))
    .unwrap_err();
    assert_eq!(
        refusals,
        vec![Refusal::EdgeEndNotReference {
            collection: "projectAreas".into(),
            end: "note".into(),
            type_id: Some("ncdb/string".into()),
        }]
    );
}

#[test]
fn the_two_ends_have_two_names() {
    let refusals = first(&schema(Some(r#"["project", "project"]"#), "", "")).unwrap_err();
    assert_eq!(
        refusals,
        vec![Refusal::EdgeEndTwice {
            collection: "projectAreas".into(),
            end: "project".into(),
        }]
    );
}

#[test]
fn each_end_has_its_index_by_its_name() {
    let text = r#"{
  "collections": {
    "projects": { "fields": {} },
    "areas": { "fields": {} },
    "projectAreas": {
      "edge": ["project", "area"],
      "fields": {
        "area": { "rule": 1, "targets": ["areas"], "type": "ncdb/ref" },
        "project": { "rule": 1, "targets": ["projects"], "type": "ncdb/ref" }
      },
      "indexes": {
        "byArea": { "equal": 0, "fields": [{ "direction": "asc", "field": "area" }] }
      }
    }
  },
  "plugins": {}
}"#;
    let refusals = first(&Draft::from_json(text).unwrap()).unwrap_err();
    assert_eq!(
        refusals,
        vec![
            Refusal::EdgeEndIndex {
                collection: "projectAreas".into(),
                end: "project".into(),
                index: "byProject".into(),
            },
            Refusal::EdgeEndIndex {
                collection: "projectAreas".into(),
                end: "area".into(),
                index: "byArea".into(),
            },
        ]
    );
}

#[test]
fn an_end_may_be_locked_as_a_link_when_it_is_a_person() {
    // RFC 0018, "One function, two cases": a reference that names the person of a personal field
    // is locked as ncdb/link; an edge's end is such a reference.
    let lock = first(&schema(
        ENDS,
        r#", "note": { "personal": { "person": "project" }, "rule": 1, "type": "ncdb/string" }"#,
        "",
    ))
    .expect("the build accepts it");
    let end = lock.field("projectAreas", "project").unwrap();
    assert_eq!(end.kind.type_id(), "ncdb/link");
}

#[test]
fn adding_an_edge_collection_is_adding_a_collection() {
    let without = r#"{ "collections": {}, "plugins": {} }"#;
    let previous = first(&Draft::from_json(without).unwrap()).unwrap();
    let next = build(&schema(ENDS, "", ""), Some(&previous), id).expect("accepted");
    assert_eq!(next.lock.model.version, 2);
}

#[test]
fn turning_a_collection_into_an_edge_is_refused() {
    let previous = first(&schema(None, "", "")).unwrap();
    let refusals = build(&schema(ENDS, "", ""), Some(&previous), id).unwrap_err();
    assert_eq!(
        refusals,
        vec![Refusal::BecameEdge {
            collection: "projectAreas".into(),
        }]
    );
}

#[test]
fn turning_an_edge_into_a_collection_is_refused() {
    let previous = first(&schema(ENDS, "", "")).unwrap();
    let refusals = build(&schema(None, "", ""), Some(&previous), id).unwrap_err();
    assert_eq!(
        refusals,
        vec![Refusal::EdgeEndsChanged {
            collection: "projectAreas".into(),
            from: "project, area".into(),
            to: String::new(),
        }]
    );
}

#[test]
fn changing_the_ends_or_their_order_is_refused() {
    let previous = first(&schema(ENDS, "", "")).unwrap();
    let refusals = build(
        &schema(Some(r#"["area", "project"]"#), "", ""),
        Some(&previous),
        id,
    )
    .unwrap_err();
    assert_eq!(
        refusals,
        vec![Refusal::EdgeEndsChanged {
            collection: "projectAreas".into(),
            from: "project, area".into(),
            to: "area, project".into(),
        }]
    );
}

#[test]
fn every_refusal_reads_as_lines() {
    let refusals = [
        Refusal::EdgeEndNotReference {
            collection: "e".into(),
            end: "a".into(),
            type_id: None,
        },
        Refusal::EdgeEndNotReference {
            collection: "e".into(),
            end: "a".into(),
            type_id: Some("ncdb/string".into()),
        },
        Refusal::EdgeEndTwice {
            collection: "e".into(),
            end: "a".into(),
        },
        Refusal::EdgeEndIndex {
            collection: "e".into(),
            end: "a".into(),
            index: "byA".into(),
        },
        Refusal::BecameEdge {
            collection: "e".into(),
        },
        Refusal::EdgeEndsChanged {
            collection: "e".into(),
            from: "a, b".into(),
            to: "b, a".into(),
        },
        Refusal::EdgeEndsChanged {
            collection: "e".into(),
            from: "a, b".into(),
            to: String::new(),
        },
    ];
    for refusal in refusals {
        let lines = refusal.lines();
        assert!(lines.len() >= 2, "{refusal:?} says what and why: {lines:?}");
        assert!(
            lines[0].starts_with("e") || lines[0].contains(" e"),
            "{lines:?}"
        );
    }
}
