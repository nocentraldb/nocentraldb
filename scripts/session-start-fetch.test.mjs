// Runs session-start-deps.mjs in throwaway clones and checks that a cloud
// session starts with a current origin/main (NOC-873). A cloud session's
// clone is shallow and its origin/main can stand where the environment's
// snapshot left it, behind HEAD; `repo:test-changes` and
// `repo:format-changes` compare the branch with origin/main, and then count
// other tickets' changes against it.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const script = join(
  dirname(fileURLToPath(import.meta.url)),
  "session-start-deps.mjs",
);
const fixtures = [];
after(() => {
  for (const dir of fixtures) rmSync(dir, { recursive: true, force: true });
});

function git(cwd, ...args) {
  const run = spawnSync(
    "git",
    ["-c", "user.email=t@example.com", "-c", "user.name=T", ...args],
    { cwd, encoding: "utf8" },
  );
  assert.equal(run.status, 0, run.stderr);
  return run.stdout.trim();
}

/** A remote whose main moved on after the clone was made. */
function staleClone() {
  const dir = mkdtempSync(join(tmpdir(), "session-start-fetch-"));
  fixtures.push(dir);
  const remote = join(dir, "remote");
  git(dir, "init", "-q", "-b", "main", remote);
  writeFileSync(join(remote, "a.txt"), "1\n");
  git(remote, "add", ".");
  git(remote, "commit", "-q", "-m", "first");
  const clone = join(dir, "clone");
  git(dir, "clone", "-q", remote, clone);
  writeFileSync(join(remote, "a.txt"), "2\n");
  git(remote, "commit", "-q", "-am", "second");
  return { clone, main: git(remote, "rev-parse", "main") };
}

function run(cwd, remote = true) {
  const env = {
    PATH: process.env.PATH,
    HOME: process.env.HOME,
    CARGO_HOME: join(cwd, "..", "cargo-home"),
  };
  if (remote) env.CLAUDE_CODE_REMOTE = "true";
  const result = spawnSync(process.execPath, [script], {
    cwd,
    encoding: "utf8",
    env,
  });
  assert.equal(result.status, 0, result.stderr);
  return result.stdout + result.stderr;
}

test("a cloud session starts with origin/main where the remote's main is", () => {
  const { clone, main } = staleClone();
  assert.notEqual(git(clone, "rev-parse", "origin/main"), main);
  assert.equal(run(clone), "");
  assert.equal(git(clone, "rev-parse", "origin/main"), main);
});

test("a fetch that fails is reported, and the session starts all the same", () => {
  const { clone } = staleClone();
  git(clone, "remote", "set-url", "origin", join(clone, "..", "missing"));
  const out = run(clone);
  assert.match(out, /could not fetch origin\/main/);
  assert.match(out, /git fetch origin main/);
});

test("outside a cloud session origin/main is left alone", () => {
  const { clone, main } = staleClone();
  const before = git(clone, "rev-parse", "origin/main");
  run(clone, false);
  assert.equal(git(clone, "rev-parse", "origin/main"), before);
  assert.notEqual(before, main);
});
