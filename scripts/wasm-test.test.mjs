// scripts/wasm-test.mjs runs ncdb-core's wasm32 test binaries in parallel
// (NOC-629). Cargo runs them one after another, and each pays about 3 s of
// runner and Node start-up before its first test, so the task took about
// 10 minutes on a warm target. These tests check the two parts of the
// script: what it asks cargo for, which binaries a build lists, and how
// the pool runs them.
import assert from "node:assert/strict";
import { globSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";
import { cargoRuns, runAll, testExecutables } from "./wasm-test.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

const artifact = (name, test, executable) =>
  JSON.stringify({
    reason: "compiler-artifact",
    target: { name, kind: [test ? "test" : "lib"] },
    profile: { test },
    executable,
  });

test("testExecutables lists every test binary of the build, and only those", () => {
  const lines = [
    artifact("ncdb_core", false, null),
    artifact("ncdb_core", true, "/t/deps/ncdb_core-1.wasm"),
    artifact("sync", true, "/t/deps/sync-2.wasm"),
    "   Compiling ncdb-core v0.5.0",
    JSON.stringify({ reason: "build-finished", success: true }),
    "",
  ];
  assert.deepEqual(testExecutables(lines.join("\n")), [
    "/t/deps/ncdb_core-1.wasm",
    "/t/deps/sync-2.wasm",
  ]);
});

test("runAll runs every binary, never more than `jobs` at once", async () => {
  let running = 0;
  let most = 0;
  const ran = [];
  const run = async (binary) => {
    running += 1;
    most = Math.max(most, running);
    await new Promise((resolve) => setTimeout(resolve, 5));
    running -= 1;
    ran.push(binary);
    return { code: 0, output: "" };
  };
  const binaries = ["a", "b", "c", "d", "e", "f", "g"];
  const failed = await runAll(binaries, { jobs: 3, run, report: () => {} });
  assert.deepEqual(failed, []);
  assert.deepEqual([...ran].sort(), binaries);
  assert.equal(most, 3);
});

test("runAll runs the rest when one binary fails, and names the failures", async () => {
  const ran = [];
  const run = async (binary) => {
    ran.push(binary);
    return { code: binary === "b" ? 1 : 0, output: `out of ${binary}` };
  };
  const reports = [];
  const failed = await runAll(["a", "b", "c"], {
    jobs: 2,
    run,
    report: (binary, result) => reports.push([binary, result.code]),
  });
  assert.deepEqual(failed, ["b"]);
  assert.deepEqual([...ran].sort(), ["a", "b", "c"]);
  assert.equal(reports.length, 3);
});

// `cargo test` also runs the crate's doc-tests (ncdb-core has two, both
// compile-fail examples), which `--no-run` does not build; the script runs
// them with `cargo test --doc` and the same arguments.
test("cargoRuns builds the test binaries and runs the doc-tests, for wasm32", () => {
  const { build, doc } = cargoRuns(["-p", "ncdb-core"]);
  const common = ["test", "--locked", "--target", "wasm32-unknown-unknown"];
  assert.deepEqual(build, [
    ...common,
    "--no-run",
    "--message-format=json-render-diagnostics",
    "-p",
    "ncdb-core",
  ]);
  assert.deepEqual(doc, [...common, "--doc", "-p", "ncdb-core"]);
});

// `cargo test --lib` or `--test <name>` runs no doc-tests, and cargo refuses
// `--doc` next to them, so a run that chooses its targets has no doc run
// (NOC-876).
test("cargoRuns has no doc run when the arguments choose the test targets", () => {
  for (const selection of [
    ["--lib"],
    ["--test", "rich_text_fold"],
    ["--test=rich_text_fold"],
    ["--tests"],
    ["--bins"],
    ["--bin", "ncdb"],
    ["--examples"],
    ["--all-targets"],
  ]) {
    const { build, doc } = cargoRuns(["-p", "ncdb-core", ...selection]);
    assert.deepEqual(build.slice(-selection.length), selection);
    assert.equal(doc, null, selection.join(" "));
  }
});

// moon caches a task by its inputs, so every task that runs this script
// lists it: a change to the script alone then runs them again (NOC-876).
test("every moon task that runs scripts/wasm-test.mjs lists it as an input", () => {
  const files = globSync("crates/*/moon.yml", { cwd: root });
  let found = 0;
  for (const file of files) {
    const tasks = parse(readFileSync(join(root, file), "utf8")).tasks ?? {};
    for (const [name, task] of Object.entries(tasks)) {
      if (!task.command?.includes("scripts/wasm-test.mjs")) continue;
      found += 1;
      assert.ok(
        task.inputs?.includes("/scripts/wasm-test.mjs"),
        `${file}: ${name} does not list /scripts/wasm-test.mjs`,
      );
    }
  }
  assert.equal(found, 6, "six tasks run scripts/wasm-test.mjs");
});
