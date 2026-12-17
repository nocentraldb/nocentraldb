// Runs check-format-files.mjs in throwaway git repositories (NOC-835): a
// base branch `main` and a branch `pr` with the pull request's commit on top.
// It asserts which changes count as a format change (a file that defines a
// format, or a line of SQL DDL or a format's version in a file that holds
// more than the format), and that a pull request whose label `format` and
// format changes disagree fails. scripts/format-files.test.mjs tests the
// list itself.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const script = join(here, "check-format-files.mjs");
const fixtures = [];
after(() => {
  for (const dir of fixtures) rmSync(dir, { recursive: true, force: true });
});

const gitIn = (dir) => (args) => {
  const result = spawnSync("git", args, { cwd: dir, encoding: "utf8" });
  assert.equal(result.status, 0, `git ${args.join(" ")}: ${result.stderr}`);
  return result.stdout;
};

const write = (dir, files) => {
  for (const [file, content] of Object.entries(files)) {
    if (content === null) {
      rmSync(join(dir, file), { force: true });
      continue;
    }
    mkdirSync(dirname(join(dir, file)), { recursive: true });
    writeFileSync(join(dir, file), content);
  }
};

/** A repository with `base` on `main` and `head` on the checked-out `pr`. */
function repo(base, head) {
  const dir = mkdtempSync(join(tmpdir(), "check-format-files-"));
  fixtures.push(dir);
  const git = gitIn(dir);
  git(["init", "--quiet", "--initial-branch=main"]);
  git(["config", "user.email", "test@example.com"]);
  git(["config", "user.name", "Test"]);
  git(["config", "commit.gpgsign", "false"]);
  write(dir, { "README.md": "fixture\n", ...base });
  git(["add", "--all"]);
  git(["commit", "--quiet", "-m", "base"]);
  git(["checkout", "--quiet", "-b", "pr"]);
  write(dir, head);
  git(["add", "--all"]);
  git(["commit", "--quiet", "--allow-empty", "-m", "NOC-1: change"]);
  return dir;
}

const run = (dir, args) => {
  const result = spawnSync(process.execPath, [script, ...args], {
    cwd: dir,
    encoding: "utf8",
  });
  return { status: result.status, out: result.stdout + result.stderr };
};

const PR = ["--base", "main", "--head", "HEAD"];
/** The check as CI runs it: with the pull request's labels. */
const pr = (base, head, labels = "") =>
  run(repo(base, head), [...PR, "--labels", labels]);

const SCHEMA = "crates/ncdb-relay/src/sqlite/schema.rs";
const VIEW_TABLE = "crates/ncdb-core/src/view/accounts.rs";
const VIEW = "crates/ncdb-core/src/view/mod.rs";
const OTHER = "crates/ncdb-core/src/view/fold.rs";

test("a change to a file that defines a format needs the label", () => {
  const files = [{ [SCHEMA]: "a\n" }, { [SCHEMA]: "a\nb\n" }];
  const without = pr(...files);
  assert.equal(without.status, 1, without.out);
  assert.match(without.out, /crates\/ncdb-relay\/src\/sqlite\/schema\.rs/);
  assert.match(without.out, /label `format`/);
  assert.match(without.out, /re-run/);
  const labelled = pr(...files, "ci,format");
  assert.equal(labelled.status, 0, labelled.out);
  assert.match(labelled.out, /crates\/ncdb-relay\/src\/sqlite\/schema\.rs/);
});

test("deleting or renaming a format file is a format change", () => {
  const deleted = pr({ [SCHEMA]: "a\n" }, { [SCHEMA]: null });
  assert.equal(deleted.status, 1, deleted.out);
  const renamed = pr(
    { [SCHEMA]: "a\nb\nc\n" },
    { [SCHEMA]: null, "crates/ncdb-relay/src/sqlite/tables.rs": "a\nb\nc\n" },
  );
  assert.equal(renamed.status, 1, renamed.out);
  assert.match(renamed.out, /sqlite\/schema\.rs/);
});

test("in a file that holds more, only a changed line of SQL DDL counts", () => {
  const base = {
    [VIEW_TABLE]:
      'fn f() {}\nconst T: &str = "CREATE TABLE IF NOT EXISTS t (a)";\n',
  };
  const code = pr(base, {
    [VIEW_TABLE]: base[VIEW_TABLE].replace("fn f() {}", "fn g() {}"),
  });
  assert.equal(code.status, 0, code.out);
  assert.match(code.out, /no format change/);
  for (const ddl of [
    "CREATE TABLE IF NOT EXISTS t (a, b)",
    "CREATE INDEX i ON t (a)",
    "create unique index i on t (a)",
    "ALTER TABLE t ADD COLUMN b",
    "DROP TABLE t",
  ]) {
    const out = pr(base, { [VIEW_TABLE]: `${base[VIEW_TABLE]}"${ddl}";\n` });
    assert.equal(out.status, 1, `${ddl}: ${out.out}`);
    assert.match(out.out, /view\/accounts\.rs: a line of SQL DDL/);
  }
  const removed = pr(base, { [VIEW_TABLE]: "fn f() {}\n" });
  assert.equal(removed.status, 1, removed.out);
});

test("a changed format version counts, other lines of its file do not", () => {
  const base = { [VIEW]: "pub const FORMAT: u64 = 2;\nfn open() {}\n" };
  const version = pr(base, {
    [VIEW]: "pub const FORMAT: u64 = 3;\nfn open() {}\n",
  });
  assert.equal(version.status, 1, version.out);
  assert.match(version.out, /view\/mod\.rs: a format's version/);
  const code = pr(base, {
    [VIEW]: "pub const FORMAT: u64 = 2;\nfn open2() {}\n",
  });
  assert.equal(code.status, 0, code.out);
});

test("DDL in a file outside the list is no format change", () => {
  const out = pr({ [OTHER]: "x\n" }, { [OTHER]: '"CREATE TABLE t (a)"\n' });
  assert.equal(out.status, 0, out.out);
});

test("a pull request without a format change passes without the label and fails with it", () => {
  const without = pr({ "docs/a.md": "a\n" }, { "docs/a.md": "b\n" }, "ci");
  assert.equal(without.status, 0, without.out);
  assert.match(without.out, /no format change/);
  const labelled = pr({ "docs/a.md": "a\n" }, { "docs/a.md": "b\n" }, "format");
  assert.equal(labelled.status, 1, labelled.out);
  assert.match(
    labelled.out,
    /carries the label `format` but changes no format/,
  );
  assert.match(labelled.out, /re-run/);
});

test("--needs-label prints whether the pull request needs the label", () => {
  const yes = run(repo({ [SCHEMA]: "a\n" }, { [SCHEMA]: "b\n" }), [
    ...PR,
    "--needs-label",
  ]);
  assert.equal(yes.status, 0, yes.out);
  assert.equal(yes.out.trim(), "true");
  const no = run(repo({ "a.md": "a\n" }, { "a.md": "b\n" }), [
    ...PR,
    "--needs-label",
  ]);
  assert.equal(no.status, 0, no.out);
  assert.equal(no.out.trim(), "false");
});

test("--diff-file reads the pull request's diff instead of git", () => {
  const dir = repo({}, {});
  const diff = join(dir, "pr.diff");
  writeFileSync(
    diff,
    [
      `diff --git a/${VIEW_TABLE} b/${VIEW_TABLE}`,
      `--- a/${VIEW_TABLE}`,
      `+++ b/${VIEW_TABLE}`,
      "@@ -1 +1,2 @@",
      " fn f() {}",
      '+"CREATE INDEX i ON t (a)"',
      `diff --git a/${SCHEMA} b/${SCHEMA}`,
      "deleted file mode 100644",
      `--- a/${SCHEMA}`,
      "+++ /dev/null",
      "@@ -1 +0,0 @@",
      "-a",
      "",
    ].join("\n"),
  );
  const out = run(dir, ["--diff-file", diff, "--needs-label"]);
  assert.equal(out.status, 0, out.out);
  assert.equal(out.out.trim(), "true");
  const listed = run(dir, ["--diff-file", diff, "--labels", ""]);
  assert.equal(listed.status, 1, listed.out);
  assert.match(listed.out, /view\/accounts\.rs/);
  assert.match(listed.out, /sqlite\/schema\.rs/);
});

test("the gate without labels lists the format files and passes", () => {
  const dir = repo({ [SCHEMA]: "a\n" }, { [SCHEMA]: "b\n" });
  gitIn(dir)(["update-ref", "refs/remotes/origin/main", "main"]);
  const out = run(dir, []);
  assert.equal(out.status, 0, out.out);
  assert.match(out.out, /sqlite\/schema\.rs/);
  assert.match(out.out, /label `format`/);
});

test("a checkout without origin/main compares nothing and says so", () => {
  const out = run(repo({}, {}), []);
  assert.equal(out.status, 0, out.out);
  assert.match(out.out, /no origin\/main/);
});

test("a usage error exits 2", () => {
  assert.equal(run(repo({}, {}), ["--nope"]).status, 2);
});

test("a removed or added line that looks like a diff header is a changed line", () => {
  const base = {
    [VIEW_TABLE]: '"-- a comment"\n-- old\n++ old\n"CREATE TABLE t (a)"\n',
  };
  const out = pr(base, {
    [VIEW_TABLE]: '"-- a comment"\n"CREATE TABLE t (a)"\n',
  });
  assert.equal(out.status, 0, out.out);
  const ddl = pr(
    { [VIEW_TABLE]: "-- CREATE TABLE t (a)\nx\n" },
    { [VIEW_TABLE]: "x\n" },
  );
  assert.equal(ddl.status, 1, ddl.out);
  assert.match(ddl.out, /view\/accounts\.rs: a line of SQL DDL/);
});

const LIST = "scripts/lib/format-files.mjs";
const NEW = "crates/ncdb-core/src/stored_file/sealed.rs";

test("an entry the pull request adds to the format list counts with main's list (NOC-959)", () => {
  const base = { [LIST]: "export const FORMAT_FILES = [\n];\n" };
  const head = {
    [LIST]: `export const FORMAT_FILES = [\n  "${NEW}",\n  "crates/ncdb-core/src/stored_files/",\n];\n`,
    [NEW]: "pub const FORMAT: u8 = 1;\n",
  };
  const without = pr(base, head);
  assert.equal(without.status, 1, without.out);
  assert.match(
    without.out,
    /scripts\/lib\/format-files\.mjs: adds crates\/ncdb-core\/src\/stored_file\/sealed\.rs to the format list/,
  );
  assert.match(
    without.out,
    /stored_file\/sealed\.rs: a file that defines a format/,
  );
  assert.equal(pr(base, head, "format").status, 0);
  // A directory entry covers the files under it.
  const dir = pr(
    { [LIST]: "[\n];\n" },
    { [LIST]: '[\n  "crates/x/",\n];\n', "crates/x/a.rs": "a\n" },
    "format",
  );
  assert.match(dir.out, /crates\/x\/a\.rs: a file that defines a format/);
});

test("an entry the pull request removes from the format list still counts (NOC-959)", () => {
  const head = {
    [LIST]: "export const FORMAT_FILES = [\n];\n",
    [SCHEMA]: "b\n",
  };
  const out = pr(
    {
      [LIST]: `export const FORMAT_FILES = [\n  "${SCHEMA}",\n];\n`,
      [SCHEMA]: "a\n",
    },
    head,
  );
  assert.equal(out.status, 1, out.out);
  assert.match(out.out, /sqlite\/schema\.rs: a file that defines a format/);
  // Removing an entry alone, with no format file changed, adds nothing.
  const removed = pr({ [LIST]: `[\n  "${NEW}",\n];\n` }, { [LIST]: "[\n];\n" });
  assert.equal(removed.status, 0, removed.out);
});
