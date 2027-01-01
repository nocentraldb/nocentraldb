// The parsed inputs and helpers shared by the CI contract tests:
// scripts/ci-workflow.test.mjs (triggers, jobs, pins, timeouts, concurrency,
// the gate command, the supply-chain rules) and
// scripts/ci-cache-workflow.test.mjs (the caches of the three parts).
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { parse, parseDocument } from "yaml";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (file) => readFileSync(join(root, file), "utf8");
export const DEPENDABOT = ".github/dependabot.yml";

/**
 * The parsed inputs every check reads. `doc` keeps the workflow's comments
 * (the action version comments, the checkout depth decision); the plain
 * object view of it is `workflow(ctx)`.
 */
export const load = () => {
  const doc = parseDocument(read(".github/workflows/ci.yml"));
  assert.deepEqual(doc.errors, [], "ci.yml does not parse");
  return {
    doc,
    pkg: JSON.parse(read("package.json")),
    workspace: parse(read("pnpm-workspace.yaml")),
    // null when the file is missing, so the check fails as an assertion.
    dependabot: existsSync(join(root, DEPENDABOT))
      ? parse(read(DEPENDABOT))
      : null,
  };
};

export const clone = (ctx) => ({
  doc: ctx.doc.clone(),
  pkg: structuredClone(ctx.pkg),
  workspace: structuredClone(ctx.workspace),
  dependabot: structuredClone(ctx.dependabot),
});

export const workflow = (ctx) => ctx.doc.toJS();

/** The jobs that each run one part of the gate, and the script each runs. */
export const PARTS = {
  "gates-core-native": "pnpm gates:core-native",
  "gates-core-wasm": "pnpm gates:core-wasm",
  "gates-other": "pnpm gates:other",
};
/** The one step after a part of the gate that is no part of it (NOC-1092). */
export const NODE_24 = "bash scripts/test-on-node-24.sh";
/** What each of these jobs runs last: its part, then what follows it. */
export const LAST_RUNS = Object.fromEntries(
  Object.entries(PARTS).map(([job, script]) => [
    job,
    job === "gates-other" ? [script, NODE_24] : [script],
  ]),
);
export const WORK_JOBS = Object.keys(PARTS);
export const [FIRST] = WORK_JOBS;
/** The first job, whose `if:` decides whether a pull request runs (NOC-782). */
export const SHOULD_RUN = "should-run";

export const steps = (ctx, job = FIRST) => workflow(ctx).jobs[job]?.steps ?? [];
export const stepsPath = (job = FIRST) => ["jobs", job, "steps"];
export const STEPS = stepsPath();

/** The step of `job` that uses `action` (owner/name), with its index. */
export const findStep = (ctx, action, job) => {
  const index = steps(ctx, job).findIndex((step) =>
    step.uses?.startsWith(`${action}@`),
  );
  assert.notEqual(index, -1, `${job}: no step uses ${action}`);
  return { index, step: steps(ctx, job)[index] };
};

/** The index of the first step of `job` that satisfies `pred`, for the mutants. */
export const at = (ctx, pred, job) => {
  const index = steps(ctx, job).findIndex(pred);
  assert.notEqual(index, -1, "no step matches");
  return index;
};
/** The first step that caches target/ (the restore), or the save with `action: "save"`. */
export const cargoStep = (ctx, action = "restore") =>
  at(
    ctx,
    (step) =>
      String(step.with?.path).includes("target") &&
      (action !== "save") === !step.uses?.startsWith("actions/cache/save@"),
  );
export const pnpmStep = (ctx) =>
  at(ctx, (step) => String(step.with?.key).startsWith("pnpm-"));
export const checkoutStep = (ctx) =>
  at(ctx, (step) => step.uses?.startsWith("actions/checkout@"));
export const runStep = (ctx, run, job) =>
  at(ctx, (step) => step.run === run, job);

/** The comment above step `index` of `job`; the first one belongs to the sequence. */
export const commentAbove = (ctx, index, job) => {
  const seq = ctx.doc.getIn(stepsPath(job), true);
  return (
    (index === 0 ? seq.commentBefore : seq.items[index].commentBefore) ?? ""
  );
};

/** Every string scalar in the parsed workflow, keys included. */
export const strings = (value) =>
  typeof value === "string"
    ? [value]
    : value && typeof value === "object"
      ? Object.entries(value).flatMap(([k, v]) => [k, ...strings(v)])
      : [];

/** `actions/cache`, `actions/cache/restore` or `actions/cache/save`, pinned. */
const CACHE_ACTION = /^actions\/cache(?:\/(restore|save))?@/;

/**
 * The cache steps of `job` in order, each with its `path` split into one
 * entry per line, its index among the steps, and its `action`: `cache`
 * (restore, then save in the post step), `restore` or `save`.
 */
export const caches = (ctx, job) =>
  steps(ctx, job)
    .map((step, index) => ({ step, index }))
    .filter(({ step }) => CACHE_ACTION.test(step.uses ?? ""))
    .map(({ step, index }) => ({
      ...step,
      index,
      action: step.uses.match(CACHE_ACTION)[1] ?? "cache",
      paths: String(step.with?.path ?? "")
        .split("\n")
        .map((path) => path.trim())
        .filter(Boolean),
    }));

/** A GitHub Actions expression, `${{ … }}`, as the workflow spells it. */
export const gh = (expression) => `\${{ ${expression} }}`;
/** A group per pull request (its ref), and one per commit for every other run. */
export const PER_RUN = gh(
  "github.event_name == 'pull_request' && github.ref || github.sha",
);
export const PR_ONLY = gh("github.event_name == 'pull_request'");

export const GATES_ARGV = [
  "moon",
  "exec",
  ":gates",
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
export const TIMEOUT_MINUTES = 75;
// The job `gates` only reads the results of the three; it never waits on
// anything that can hang.
export const COLLECT_TIMEOUT_MINUTES = 5;
// `always()`: a skipped required check counts as passed, so `gates` must run,
// and fail, when a part failed, was cancelled or was skipped. It is skipped
// only when `should-run` was, on a pull request that does not run CI (a
// draft, a lower pull request of a stack; NOC-782), and then counts as passed
// on purpose.
export const COLLECT = {
  needs: [SHOULD_RUN, ...WORK_JOBS],
  if: gh(`always() && needs.${SHOULD_RUN}.result == 'success'`),
  concurrency: {
    group: `ci-gates-${PER_RUN}`,
    "cancel-in-progress": PR_ONLY,
  },
  "runs-on": "ubuntu-latest",
  "timeout-minutes": COLLECT_TIMEOUT_MINUTES,
  steps: [
    {
      name: "Every part of the gate passed",
      env: { RESULTS: gh("toJSON(needs.*.result)") },
      run: `echo "$RESULTS"\njq -e 'all(.[]; . == "success")' <<< "$RESULTS"\n`,
    },
  ],
};
/** A part's concurrency: one group per job, by ref on a pull request, else by SHA. */
export const concurrency = (job) => ({
  group: `ci-${job}-${PER_RUN}`,
  "cancel-in-progress": PR_ONLY,
});
// Each job keeps its own Cargo cache: `github.job` is the job's id. The root
// Cargo.toml holds the profiles: a new one saves a new entry (NOC-875).
export const CARGO_KEY = `cargo-${gh("runner.os")}-${gh("github.job")}-${gh("hashFiles('rust-toolchain.toml', 'Cargo.lock', 'Cargo.toml')")}`;
// Dependabot proposes updates for the SHA-pinned actions only, resolving each
// pin together with its version comment. npm and cargo are left out on
// purpose (see docs/repository.md): adding one changes this declared list.
export const DEPENDABOT_UPDATES = [
  {
    "package-ecosystem": "github-actions",
    directory: "/",
    schedule: { interval: "weekly" },
  },
];
export const PNPM_KEY = `pnpm-${gh("runner.os")}-${gh("hashFiles('.prototools', 'pnpm-lock.yaml')")}`;
