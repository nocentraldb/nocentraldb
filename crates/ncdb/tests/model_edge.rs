//! `ncdb model build` on `nc.edge` (RFC 0018, R1, "The form"), run as a
//! developer runs it: on a TypeScript schema, through Node.js, in a project
//! directory. The lock holds the edge as the RFC writes it, and a later
//! schema that changes its ends is refused.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

/// The RFC's projects, areas and `projectAreas`, with `edge` as written.
fn schema(edge: &str) -> String {
    format!(
        r#"export const model = nc.model({{
  projects: nc.collection({{ name: nc.string() }}),
  areas: nc.collection({{ name: nc.string() }}),
  projectAreas: {edge},
}});
"#
    )
}

fn project() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ncdb-model-edge-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes a schema module that imports the SDK of this repository.
fn write_schema(dir: &Path, body: &str) {
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/sdk/src/index.ts");
    let sdk = fs::canonicalize(sdk).unwrap();
    fs::write(
        dir.join("model.ts"),
        format!("import {{ nc }} from {:?};\n{body}", sdk.to_str().unwrap()),
    )
    .unwrap();
}

/// Runs `ncdb model build` in `dir`: its exit code and its output.
fn build(dir: &Path) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_ncdb"))
        .args(["model", "build"])
        .current_dir(dir)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.code().unwrap(), text)
}

fn lock(dir: &Path) -> String {
    fs::read_to_string(dir.join("model.lock.json")).unwrap()
}

/// The entry of `projectAreas` in the RFC, with `since` of a first build.
const RFC: &str = r#"    "projectAreas": {
      "edge": ["project", "area"],
      "fields": {
        "area": { "rule": 1, "since": 1, "targets": ["areas"], "type": "ncdb/ref" },
        "project": { "rule": 1, "since": 1, "targets": ["projects"], "type": "ncdb/ref" }
      },
      "indexes": {
        "byArea": { "equal": 1, "fields": [{ "direction": "asc", "field": "area" }], "since": 1 },
        "byProject": { "equal": 1, "fields": [{ "direction": "asc", "field": "project" }], "since": 1 }
      },
      "since": 1
    }"#;

#[test]
fn the_lock_holds_the_edge_as_the_rfc_writes_it() {
    let dir = project();
    write_schema(
        &dir,
        &schema(r#"nc.edge({ project: "projects", area: "areas" })"#),
    );
    let (code, text) = build(&dir);
    assert_eq!(code, 0, "{text}");
    // The canonical form spreads the RFC's short objects over lines.
    let tight = |text: &str| text.split_whitespace().collect::<String>();
    let lock = lock(&dir);
    assert!(tight(&lock).contains(&tight(RFC)), "{lock}");
}

#[test]
fn a_schema_that_swaps_the_ends_is_refused_and_keeps_the_lock() {
    let dir = project();
    write_schema(
        &dir,
        &schema(r#"nc.edge({ project: "projects", area: "areas" })"#),
    );
    assert_eq!(build(&dir).0, 0);
    let before = lock(&dir);
    write_schema(
        &dir,
        &schema(r#"nc.edge({ area: "areas", project: "projects" })"#),
    );
    let (code, text) = build(&dir);
    assert_eq!(code, 1, "{text}");
    assert!(
        text.contains("edge projectAreas: its ends change from project, area to area, project."),
        "{text}"
    );
    assert_eq!(lock(&dir), before);
}

#[test]
fn a_field_that_takes_an_end_name_is_refused() {
    let dir = project();
    write_schema(
        &dir,
        &schema(
            r#"nc.edge({ project: "projects", area: "areas" }, { area: nc.string() } as never)"#,
        ),
    );
    let (code, text) = build(&dir);
    assert_eq!(code, 1, "{text}");
    assert!(
        text.contains("projectAreas.area: the field takes the name of an end of the edge"),
        "{text}"
    );
}
