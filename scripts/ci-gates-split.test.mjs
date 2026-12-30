// CI runs `pnpm gates` in three parallel jobs (NOC-714): the ncdb-core native
// suites, the ncdb-core wasm suites, and everything else. Each job runs a
// script of the root package.json, `pnpm gates:<part>`, which runs part of the
// tasks with the same flags as `pnpm gates`. This test asks moon itself which
// tasks each part runs (its query engine and its action graph) and asserts:
//
// - the three parts together run exactly the tasks `pnpm gates` runs, so
//   every pull request still runs every gate;
// - each of the four ncdb-core suites runs in its own part only, which is the
//   point of the split;
// - each part's flags are those of `pnpm gates`: forced, uncached, HEAD
//   against itself, continuing past failures.
//
// scripts/ci-workflow.test.mjs holds the workflow to running those scripts.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";
import { NODE_24 } from "./lib/ci-workflow.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (file) => readFileSync(join(root, file), "utf8");
const pkg = JSON.parse(read("package.json"));
const ci = parse(read(".github/workflows/ci.yml"));

/** The suites that dominate the gate's time, and the part each runs in. */
const SUITES = {
  "ncdb-core:test": "gates-core-native",
  "ncdb-core:test-rich-text": "gates-core-native",
  "ncdb-core:test-wasm": "gates-core-wasm",
  "ncdb-core:test-wasm-rich-text": "gates-core-wasm",
};

/** The flags every part shares with `pnpm gates`. */
const FLAGS = [
  "--force",
  "--base",
  "HEAD",
  "--head",
  "HEAD",
  "--on-failure",
  "continue",
  "--summary",
  "normal",
];

/** Splits a package.json script into words, honouring single quotes. */
const words = (script) =>
  [...script.matchAll(/'([^']*)'|(\S+)/g)].map(([, quoted, bare]) =>
    quoted === undefined ? bare : quoted,
  );

/** A `moon exec` script as its targets, its query and its other flags. */
const parseExec = (script) => {
  const argv = words(script);
  assert.deepEqual(argv.slice(0, 2), ["moon", "exec"], script);
  const firstFlag = argv.findIndex((word) => word.startsWith("--"));
  const targets = argv.slice(2, firstFlag);
  const flags = argv.slice(firstFlag);
  const q = flags.indexOf("--query");
  const query = q === -1 ? undefined : flags[q + 1];
  if (q !== -1) flags.splice(q, 2);
  return { targets, query, flags };
};

const moon = (...args) => {
  const run = spawnSync("moon", args, {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
  });
  assert.equal(run.status, 0, `moon ${args.join(" ")}: ${run.stderr}`);
  return JSON.parse(run.stdout);
};

/** Every task moon knows, or those a query selects, by `project:task`. */
const tasks = (query) =>
  new Map(
    Object.entries(
      moon("query", "tasks", ...(query ? [query] : [])).tasks,
    ).flatMap(([project, byId]) =>
      Object.entries(byId).map(([id, task]) => [`${project}:${id}`, task]),
    ),
  );

/** The tasks that run nothing themselves, such as every project's `gates`. */
const noops = () =>
  new Set(
    [...tasks().entries()]
      .filter(([, task]) => task.command === "noop" && !task.script)
      .map(([target]) => target),
  );

/**
 * The targets `moon exec <targets> --query <query>` starts from: each
 * target, `:task` for every project that has the task, kept only when the
 * query selects it. The query filters the targets, not their dependencies.
 */
const selected = ({ targets, query }) => {
  const pool = [...tasks(query).keys()];
  return targets.flatMap((target) =>
    target.startsWith(":")
      ? pool.filter((id) => id.endsWith(target))
      : pool.filter((id) => id === target),
  );
};

/**
 * The tasks the action graph of `targets` runs, as a sorted list, without
 * the no-op tasks that only collect others: `pnpm gates` reaches
 * `ncdb-core:gates`, a part reaches `ncdb-core:gates-native` instead.
 */
const runs = (targets) => {
  assert.ok(targets.length > 0, "no target selected");
  const { data } = moon("action-graph", "--json", ...targets);
  return [
    ...new Set(
      Object.values(data)
        .filter((node) => node.action === "run-task")
        .map((node) => node.params.target)
        .filter((target) => !NOOPS.has(target)),
    ),
  ].sort();
};

const NOOPS = noops();

/** The CI jobs that run a part of the gate, with the script each runs. */
const parts = () =>
  Object.entries(ci.jobs)
    .filter(([id]) => id !== "gates" && id !== "should-run")
    .map(([id, job]) => {
      // The last command but the Node 24 tests, which are no part of the
      // gate; scripts/ci-workflow.test.mjs holds which job runs them. Only
      // the Cargo cache save, a `uses` step, follows.
      const last = job.steps
        .filter((step) => step.run && step.run !== NODE_24)
        .at(-1)?.run;
      const match = /^pnpm (gates:[\w-]+)$/.exec(last);
      assert.ok(match, `${id} does not run pnpm gates:<part> last: ${last}`);
      const script = pkg.scripts[match[1]];
      assert.ok(script, `package.json has no script ${match[1]}`);
      return { id, exec: parseExec(script) };
    });

test("the parts are the native suites, the wasm suites and everything else", () => {
  assert.deepEqual(
    parts().map(({ id }) => id),
    ["gates-core-native", "gates-core-wasm", "gates-other"],
  );
});

test("each part runs with the flags of pnpm gates", () => {
  const gates = parseExec(pkg.scripts.gates);
  assert.deepEqual(gates.flags, FLAGS);
  for (const { id, exec } of parts()) assert.deepEqual(exec.flags, FLAGS, id);
});

test("the three parts together run exactly the tasks pnpm gates runs", () => {
  const all = runs(selected(parseExec(pkg.scripts.gates)));
  const union = [
    ...new Set(parts().flatMap(({ exec }) => runs(selected(exec)))),
  ].sort();
  assert.deepEqual(union, all);
  for (const suite of Object.keys(SUITES)) assert.ok(all.includes(suite));
});

test("each ncdb-core suite runs in its own part and in no other", () => {
  for (const { id, exec } of parts()) {
    const ran = runs(selected(exec));
    for (const [suite, part] of Object.entries(SUITES)) {
      assert.equal(ran.includes(suite), part === id, `${suite} in ${id}`);
    }
  }
});
