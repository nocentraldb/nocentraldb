// The vitest tasks of `pnpm gates` (NOC-615). moon runs the `test` task of
// every TypeScript project (.moon/tasks/typescript.yml) in parallel, each as
// its own vitest process. By default every one of them keeps its module
// cache in the workspace root's node_modules/.vitest-cache, with one
// metadata file; after a lockfile change the first process to start deletes
// that directory while the others write into it, and a run fails at
// start-up with ENOENT or ENOTEMPTY. So each project keeps its own cache.
//
// The test runs the task's own command in a throwaway workspace of two
// projects and checks where the cache lands.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  existsSync,
  globSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const VITEST = join(root, "node_modules", ".bin", "vitest");
const CACHE = join("node_modules", ".vitest-cache");

const inherited = () =>
  parse(readFileSync(join(root, ".moon/tasks/typescript.yml"), "utf8")).tasks;

/** A workspace with two projects, `a` and `b`, each with one passing test. */
const workspace = () => {
  const dir = mkdtempSync(join(tmpdir(), "vitest-gate-"));
  writeFileSync(join(dir, "pnpm-workspace.yaml"), 'packages:\n  - "*"\n');
  writeFileSync(join(dir, "pnpm-lock.yaml"), "lockfileVersion: '9.0'\n");
  writeFileSync(join(dir, "package.json"), '{ "private": true }\n');
  for (const name of ["a", "b"]) {
    mkdirSync(join(dir, name, "node_modules"), { recursive: true });
    writeFileSync(
      join(dir, name, "package.json"),
      `{ "name": "${name}", "type": "module" }\n`,
    );
    writeFileSync(
      join(dir, name, "one.test.js"),
      "test('one', () => expect(1).toBe(1));\n",
    );
  }
  return dir;
};

/** Runs the task's command in `cwd`, as moon does, with vitest from the repository. */
const runTask = (command, cwd) => {
  const [tool, ...args] = command.trim().split(/\s+/);
  assert.equal(tool, "vitest", "the test task does not run vitest");
  const run = spawnSync(VITEST, [...args, "--globals"], {
    cwd,
    encoding: "utf8",
    timeout: 120_000,
  });
  assert.equal(
    run.status,
    0,
    `vitest failed in ${cwd}:\n${run.stdout}\n${run.stderr}`,
  );
};

test("each TypeScript project's vitest keeps its module cache in its own node_modules", () => {
  const dir = workspace();
  try {
    runTask(inherited().test.command, join(dir, "a"));
    assert.ok(
      existsSync(join(dir, "a", CACHE)),
      "project a's module cache is not in a/node_modules/.vitest-cache",
    );
    assert.ok(
      !existsSync(join(dir, CACHE)),
      "project a wrote its module cache into the workspace root, which every project shares",
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a project that clears its stale cache leaves another project's cache alone", () => {
  const dir = workspace();
  try {
    runTask(inherited().test.command, join(dir, "b"));
    const cached = (from) =>
      globSync("**/.vitest-cache/**/*", { cwd: from, withFileTypes: true })
        .filter((entry) => entry.isFile() && entry.name !== "_metadata.json")
        .map((entry) => join(entry.parentPath, entry.name));
    const bs = cached(dir);
    assert.ok(bs.length > 0, "b's vitest cached no module");
    // The lockfile changed since the caches were written: a's vitest clears
    // the cache it uses.
    for (const metadata of globSync("**/.vitest-cache/_metadata.json", {
      cwd: dir,
    })) {
      writeFileSync(join(dir, metadata), '{ "lockfileHash": "stale" }\n');
    }
    runTask(inherited().test.command, join(dir, "a"));
    for (const file of bs)
      assert.ok(existsSync(file), `a's vitest deleted b's ${file}`);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
