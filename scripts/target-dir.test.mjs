// Cargo creates a missing target directory by making a temporary directory
// beside it and renaming that onto it (cargo-util,
// create_dir_all_excluded_from_backups_atomic). A task with its own
// CARGO_TARGET_DIR inside target/, such as target/rich-text, first creates
// target/ as a plain, empty directory, then its own temporary directory in
// it. When another cargo's rename replaces that empty target/ in between,
// the second step fails: "No such file or directory ... target/rich-textXXXX"
// (NOC-781). Once target/ exists, cargo never renames onto it.
//
// So repo:target-dir creates target/ before any cargo runs, and this test
// holds every task that runs cargo to waiting for it, and the task to doing
// its job.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const SCRIPT = join(root, "scripts", "target-dir.mjs");
const TASK = "repo:target-dir";

/** The tag cargo writes into a target directory it creates. */
const CACHEDIR_TAG = `Signature: 8a477f597d28d172789f06886806bc55
# This file is a cache directory tag created by cargo.
# For information about cache directory tags see https://bford.info/cachedir/
`;

/** Every task moon knows, by `project:task`. */
const tasks = () => {
  const run = spawnSync("moon", ["query", "tasks"], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
  });
  assert.equal(run.status, 0, `moon query tasks: ${run.stderr}`);
  return new Map(
    Object.entries(JSON.parse(run.stdout).tasks).flatMap(([project, byId]) =>
      Object.entries(byId).map(([id, task]) => [`${project}:${id}`, task]),
    ),
  );
};

/**
 * Whether a task runs cargo: its command or arguments name cargo, its
 * environment sets a Cargo variable, or it waits for the Rust toolchain,
 * which every task that runs cargo through a script does (the SDK's test,
 * the root tests).
 */
const runsCargo = (task) =>
  /\bcargo\b/.test([task.command, ...(task.args ?? [])].join(" ")) ||
  Object.keys(task.env ?? {}).some((name) => name.startsWith("CARGO_")) ||
  (task.deps ?? []).some(({ target }) => target === "repo:rust-toolchain");

/** Every task `target` waits for, directly or through another task. */
const closure = (all, target) => {
  const seen = new Set();
  const visit = (id) => {
    for (const { target: dep } of all.get(id)?.deps ?? []) {
      if (!seen.has(dep)) {
        seen.add(dep);
        visit(dep);
      }
    }
  };
  visit(target);
  return seen;
};

test("every task that runs cargo waits for repo:target-dir", () => {
  const all = tasks();
  assert.ok(all.has(TASK), `${TASK} does not exist`);
  const cargo = [...all].filter(([, task]) => runsCargo(task));
  assert.ok(cargo.some(([id]) => id === "ncdb-core:test-rich-text"));
  const missing = cargo
    .map(([id]) => id)
    .filter((id) => id !== TASK && !closure(all, id).has(TASK));
  assert.deepEqual(missing, [], "tasks that run cargo before target/ exists");
});

test("repo:target-dir runs nothing that uses target/ and is never cached", () => {
  const all = tasks();
  const task = all.get(TASK);
  assert.ok(task, `${TASK} does not exist`);
  assert.equal(task.options.cache, false, "a cached run skips the mkdir");
  for (const dep of closure(all, TASK)) {
    assert.ok(!runsCargo(all.get(dep)), `${TASK} waits for ${dep}`);
  }
});

const inTemp = (body) => {
  const dir = mkdtempSync(join(tmpdir(), "target-dir-"));
  try {
    body(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
};

const runScript = (cwd) => {
  const run = spawnSync(process.execPath, [SCRIPT], {
    cwd,
    encoding: "utf8",
  });
  assert.equal(run.status, 0, run.stderr);
};

test("the script creates target/ with the tag cargo writes", () => {
  inTemp((dir) => {
    runScript(dir);
    assert.ok(statSync(join(dir, "target")).isDirectory());
    assert.equal(
      readFileSync(join(dir, "target", "CACHEDIR.TAG"), "utf8"),
      CACHEDIR_TAG,
    );
  });
});

test("the script keeps an existing target/ and its contents", () => {
  inTemp((dir) => {
    mkdirSync(join(dir, "target", "debug"), { recursive: true });
    writeFileSync(join(dir, "target", "CACHEDIR.TAG"), "kept");
    writeFileSync(join(dir, "target", "debug", "built"), "kept");
    runScript(dir);
    runScript(dir);
    assert.equal(
      readFileSync(join(dir, "target", "CACHEDIR.TAG"), "utf8"),
      "kept",
    );
    assert.equal(
      readFileSync(join(dir, "target", "debug", "built"), "utf8"),
      "kept",
    );
  });
});
