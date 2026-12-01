//! `ncdb model check --against <base lock> [<new lock>]` (NOC-704; Carsten,
//! 2026-11-30, A): passes exactly when the new lock is an additive change
//! of the base lock, by the core's rule, and reads no schema.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use ncdb_core::model_lock::{Draft, ModelId, build};

/// RFC 0005's lock at model version 2, an additive change of [`lock_v1`].
const EXAMPLE: &str = include_str!("../../ncdb-core/tests/model_lock/rfc-0005-v2.lock.json");

const ID: ModelId = ModelId([
    0x6f, 0x1c, 0x0e, 0x2a, 0x9b, 0x7d, 0x4c, 0x3e, 0x8a, 0x5f, 0x0b, 0x1d, 0x2c, 0x3e, 0x4f, 0x5a,
]);

/// The lock of version 1 with RFC 0005's model.id.
fn lock_v1() -> String {
    let draft = r#"{ "plugins": {}, "collections": { "tasks": {
        "fields": {
          "title": { "description": "One line; what has to be done.", "rule": 1, "type": "ncdb/string" },
          "status": { "options": ["open", "in_progress", "done"], "rule": 1, "type": "ncdb/choice" },
          "priority": { "rule": 1, "type": "ncdb/int" },
          "dependsOn": { "rule": 1, "targets": ["tasks"], "type": "ncdb/links" } },
        "computed": ["blocked"], "views": ["ready"],
        "indexes": { "byStatusPriority": { "equal": 1, "fields": [{ "direction": "asc", "field": "status" }, { "direction": "asc", "field": "priority" }] } } } } }"#;
    let draft = Draft::from_json(draft).unwrap();
    build(&draft, None, || ID).unwrap().lock.to_canonical_json()
}

/// A fresh project directory holding `files`.
fn project(files: &[(&str, &str)]) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ncdb-against-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    for (path, text) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

/// Runs `ncdb` in `dir` with no `node` on PATH, so a run that reached for
/// the schema would fail.
fn ncdb(dir: &Path, args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_ncdb"))
        .args(args)
        .current_dir(dir)
        .env("PATH", dir.join("no-bin"))
        .output()
        .unwrap();
    Run {
        code: output.status.code().unwrap(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

const V2_REPORT: &str = "model.lock.json: model version 1 -> 2
  + collection people (2 personal fields)
  + tasks.archived    ncdb/boolean
  + tasks.assignee    ncdb/link -> people
  + tasks.estimate    ncdb/float
  + tasks.notesAboutAssignee ncdb/string, personal to tasks.assignee
  + tasks.tags        ncdb/set of ncdb/string
  + index tasks.byPriorityDesc (priority desc)
additive: clients on model version 1 keep every change written under version 2.
";

#[test]
fn an_additive_change_passes_and_lists_what_it_adds() {
    let v1 = lock_v1();
    let dir = project(&[("base.lock.json", &v1), ("model.lock.json", EXAMPLE)]);
    let run = ncdb(&dir, &["model", "check", "--against", "base.lock.json"]);
    assert_eq!((run.code, run.stderr.as_str()), (0, ""));
    assert_eq!(run.stdout, V2_REPORT);
    assert_eq!(
        fs::read_to_string(dir.join("model.lock.json")).unwrap(),
        EXAMPLE
    );
    assert_eq!(fs::read_to_string(dir.join("base.lock.json")).unwrap(), v1);
}

#[test]
fn the_new_lock_can_be_named_after_the_base_lock_or_with_lock() {
    let v1 = lock_v1();
    let dir = project(&[
        ("main/model.lock.json", &v1),
        ("pr/model.lock.json", EXAMPLE),
    ]);
    let named = ncdb(
        &dir,
        &[
            "model",
            "check",
            "--against",
            "main/model.lock.json",
            "pr/model.lock.json",
        ],
    );
    assert_eq!(named.code, 0, "{}", named.stderr);
    let expected = V2_REPORT.replacen("model.lock.json", "pr/model.lock.json", 1);
    assert_eq!(named.stdout, expected);
    let with_lock = ncdb(
        &dir,
        &[
            "model",
            "check",
            "--lock",
            "pr/model.lock.json",
            "--against",
            "main/model.lock.json",
        ],
    );
    assert_eq!(with_lock.code, 0, "{}", with_lock.stderr);
    assert_eq!(with_lock.stdout, expected);
}

#[test]
fn an_unchanged_lock_passes() {
    let dir = project(&[("base.lock.json", EXAMPLE), ("model.lock.json", EXAMPLE)]);
    let run = ncdb(&dir, &["model", "check", "--against", "base.lock.json"]);
    assert_eq!((run.code, run.stderr.as_str()), (0, ""));
    assert_eq!(
        run.stdout,
        "additive: clients on model version 2 keep every change written under version 2.\n"
    );
}

#[test]
fn a_change_that_is_not_additive_is_refused_with_a_non_zero_exit() {
    let v1 = lock_v1();
    let dir = project(&[("base.lock.json", EXAMPLE), ("model.lock.json", &v1)]);
    let run = ncdb(&dir, &["model", "check", "--against", "base.lock.json"]);
    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr.starts_with(
            "model.lock.json: refused, the change is not additive (model version stays 2)\n  x model.version: 1 is lower than 2.\n    The lock is older than the previous one; it is not its successor.\n"
        ),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains("\n  x collection people: removed."),
        "{}",
        run.stderr
    );
    assert_eq!(fs::read_to_string(dir.join("model.lock.json")).unwrap(), v1);
}

#[test]
fn a_missing_lock_is_refused() {
    let dir = project(&[("model.lock.json", EXAMPLE)]);
    let run = ncdb(&dir, &["model", "check", "--against", "base.lock.json"]);
    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        "base.lock.json: missing; --against needs the base lock to compare with.\n"
    );
    let dir = project(&[("base.lock.json", EXAMPLE)]);
    let run = ncdb(&dir, &["model", "check", "--against", "base.lock.json"]);
    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        "model.lock.json: missing; run ncdb model build.\n"
    );
}

#[test]
fn an_unreadable_lock_is_refused() {
    let dir = project(&[
        ("base.lock.json", "not a lock"),
        ("model.lock.json", EXAMPLE),
    ]);
    let run = ncdb(&dir, &["model", "check", "--against", "base.lock.json"]);
    assert_eq!(run.code, 1);
    assert!(
        run.stderr.starts_with("base.lock.json: cannot be read: "),
        "{}",
        run.stderr
    );
    let edited = EXAMPLE.replace("\"ncdb/float\"", "\"ncdb/int\"");
    let v1 = lock_v1();
    let dir = project(&[("base.lock.json", &v1), ("model.lock.json", &edited)]);
    let run = ncdb(&dir, &["model", "check", "--against", "base.lock.json"]);
    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        "model.lock.json: its model.hash does not match its content, so it was edited by hand. Restore it from version control, and change the schema instead.\n"
    );
}

#[test]
fn the_schema_is_not_read() {
    let v1 = lock_v1();
    let files = [
        ("base.lock.json", v1.as_str()),
        ("model.lock.json", EXAMPLE),
        ("model.ts", "throw new Error(\"boom\");\n"),
    ];
    let dir = project(&files);
    let run = ncdb(&dir, &["model", "check", "--against", "base.lock.json"]);
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (0, V2_REPORT),
        "{}",
        run.stderr
    );
    let run = ncdb(
        &dir,
        &[
            "model",
            "check",
            "--model",
            "nowhere.ts",
            "--against",
            "base.lock.json",
        ],
    );
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (0, V2_REPORT),
        "{}",
        run.stderr
    );
}

#[test]
fn against_is_a_usage_error_where_it_does_not_fit() {
    let dir = project(&[("base.lock.json", EXAMPLE), ("model.lock.json", EXAMPLE)]);
    for (args, error) in [
        (
            &["model", "check", "--against"][..],
            "--against needs a path",
        ),
        (
            &["model", "check", "--against", "--lock", "x"][..],
            "--against needs a path",
        ),
        (
            &["model", "build", "--against", "base.lock.json"][..],
            "unknown option: --against",
        ),
        (
            &["model", "check", "base.lock.json"][..],
            "unknown option: base.lock.json",
        ),
        (
            &[
                "model",
                "check",
                "--against",
                "base.lock.json",
                "model.lock.json",
                "--lock",
                "x",
            ][..],
            "--against takes the new lock after the base lock or from --lock, not both",
        ),
    ] {
        let run = ncdb(&dir, args);
        assert_eq!(run.code, 2, "{args:?}");
        assert!(
            run.stderr.starts_with(&format!("ncdb: {error}\nusage: ")),
            "{args:?}: {}",
            run.stderr
        );
    }
}
