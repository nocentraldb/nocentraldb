//! A through field in an index (RFC 0018, "An index through a reference,
//! with fields of the referenced object", "The form"): `reference.field`,
//! where the reference is a reference field of the collection and the
//! field is declared, with one field type that an index takes, in every
//! collection the reference names. One step only. The lock writes the
//! through field as its path.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::model_lock::{Draft, ModelId, ModelLock, Refusal, build};

/// The RFC's model: areas, projects and the edge `projectAreas`, whose
/// index `active` holds `fields` with `equal` 2; `project` names
/// `targets`, and `extra` is added to the collections.
fn schema(targets: &str, fields: &str, extra: &str) -> Draft {
    let text = format!(
        r#"{{
  "collections": {{
    "areas": {{ "fields": {{ "name": {{ "rule": 1, "type": "ncdb/string" }} }} }},
    "projects": {{ "fields": {{
      "state": {{ "options": ["active", "done"], "rule": 1, "type": "ncdb/choice" }},
      "priority": {{ "rule": 1, "type": "ncdb/int" }},
      "tags": {{ "of": {{ "type": "ncdb/string" }}, "rule": 1, "type": "ncdb/set" }},
      "area": {{ "rule": 1, "targets": ["areas"], "type": "ncdb/ref" }}
    }} }},
    "goals": {{ "fields": {{
      "state": {{ "options": ["active", "done"], "rule": 1, "type": "ncdb/choice" }},
      "priority": {{ "rule": 1, "type": "ncdb/float" }}
    }} }}{extra},
    "projectAreas": {{
      "edge": ["project", "area"],
      "fields": {{
        "area": {{ "rule": 1, "targets": ["areas"], "type": "ncdb/ref" }},
        "project": {{ "rule": 1, "targets": {targets}, "type": "ncdb/ref" }},
        "note": {{ "rule": 1, "type": "ncdb/string" }}
      }},
      "indexes": {{
        "active": {{ "equal": 2, "fields": {fields} }},
        "byArea": {{ "equal": 1, "fields": [{{ "direction": "asc", "field": "area" }}] }},
        "byProject": {{ "equal": 1, "fields": [{{ "direction": "asc", "field": "project" }}] }}
      }}
    }}
  }},
  "plugins": {{}}
}}"#
    );
    Draft::from_json(&text).expect("the schema reads")
}

/// The fields of `active`: `area`, then `second` ascending, then `third`
/// descending.
fn fields(second: &str, third: &str) -> String {
    format!(
        r#"[{{ "direction": "asc", "field": "area" }}, {{ "direction": "asc", "field": "{second}" }}, {{ "direction": "desc", "field": "{third}" }}]"#
    )
}

const PROJECTS: &str = r#"["projects"]"#;

fn first(draft: &Draft) -> Result<ModelLock, Vec<Refusal>> {
    build(draft, None, || ModelId([7; 16])).map(|built| built.lock)
}

#[test]
fn the_lock_writes_a_through_field_as_its_path() {
    let lock = first(&schema(
        PROJECTS,
        &fields("project.state", "project.priority"),
        "",
    ))
    .expect("an index through a reference builds");
    let json = lock.to_canonical_json();
    assert!(
        json.contains(r#"{ "direction": "asc", "field": "project.state" }"#),
        "{json}"
    );
    assert!(
        json.contains(r#"{ "direction": "desc", "field": "project.priority" }"#),
        "{json}"
    );
    assert_eq!(ModelLock::from_json(&json).unwrap(), lock);
}

#[test]
fn the_reference_must_be_a_reference_field_of_the_collection() {
    for (path, type_id) in [("note.state", Some("ncdb/string")), ("owner.state", None)] {
        let refusals = first(&schema(PROJECTS, &fields(path, "project.priority"), "")).unwrap_err();
        assert_eq!(
            refusals,
            vec![Refusal::ThroughNotReference {
                collection: "projectAreas".into(),
                index: "active".into(),
                field: path.into(),
                type_id: type_id.map(Into::into),
            }],
            "{path}"
        );
    }
}

#[test]
fn the_field_must_be_declared_in_every_collection_the_reference_names() {
    let refusals = first(&schema(
        r#"["projects", "areas"]"#,
        &fields("project.state", "project.priority"),
        "",
    ))
    .unwrap_err();
    assert_eq!(
        refusals,
        vec![
            Refusal::ThroughUnknownField {
                collection: "projectAreas".into(),
                index: "active".into(),
                field: "project.state".into(),
                target: "areas".into(),
            },
            Refusal::ThroughUnknownField {
                collection: "projectAreas".into(),
                index: "active".into(),
                field: "project.priority".into(),
                target: "areas".into(),
            },
        ]
    );
}

#[test]
fn the_field_must_have_one_field_type_in_every_target() {
    let refusals = first(&schema(
        r#"["projects", "goals"]"#,
        &fields("project.state", "project.priority"),
        "",
    ))
    .unwrap_err();
    assert_eq!(
        refusals,
        vec![Refusal::ThroughTypesDiffer {
            collection: "projectAreas".into(),
            index: "active".into(),
            field: "project.priority".into(),
        }]
    );
    // One type in each of two targets builds.
    first(&schema(
        r#"["projects", "goals"]"#,
        &fields("project.state", "note"),
        "",
    ))
    .expect("state is one choice in both targets");
}

#[test]
fn the_field_must_be_one_an_index_takes() {
    let refusals = first(&schema(
        PROJECTS,
        &fields("project.tags", "project.priority"),
        "",
    ))
    .unwrap_err();
    assert_eq!(
        refusals,
        vec![Refusal::IndexNotIndexable {
            collection: "projectAreas".into(),
            index: "active".into(),
            field: "project.tags".into(),
            type_id: "ncdb/set".into(),
        }]
    );
}

#[test]
fn a_through_field_takes_one_step_only() {
    let refusals = first(&schema(
        PROJECTS,
        &fields("project.area.name", "project.priority"),
        "",
    ))
    .unwrap_err();
    assert_eq!(
        refusals,
        vec![Refusal::ThroughTwoSteps {
            collection: "projectAreas".into(),
            index: "active".into(),
            field: "project.area.name".into(),
        }]
    );
}

#[test]
fn a_refusal_of_a_through_field_names_the_path() {
    let refusals = first(&schema(
        r#"["projects", "areas"]"#,
        &fields("project.state", "note.x"),
        "",
    ))
    .unwrap_err();
    let lines: Vec<String> = refusals.iter().flat_map(Refusal::lines).collect();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("project.state") && l.contains("areas")),
        "{lines:?}"
    );
    assert!(lines.iter().any(|l| l.contains("note.x")), "{lines:?}");
}
