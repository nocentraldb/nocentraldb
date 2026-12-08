// Asserts the invariants of .github/workflows/ci.yml that the design review
// made binding: the triggers and permissions, the check name `gates`, the
// full uncached gate and its exact command, the supply-chain rules, the cache
// scope and bounds, the job timeouts and the concurrency policy, and the
// Dependabot configuration that keeps the action pins current.
//
// The gate runs in three parallel jobs (NOC-714): the ncdb-core native
// suites, the ncdb-core wasm suites, and everything else. Each sets itself up
// the same way and keeps its own Cargo cache. The required check `gates` is a
// fourth job that needs the three and passes only when all three passed.
// scripts/ci-gates-split.test.mjs proves that the three together run every
// task `pnpm gates` runs.
//
// Every file is parsed (YAML with the `yaml` package, JSON with JSON.parse)
// and checked by structure, never by matching lines of text, and every check
// asserts the declared value rather than a range. Each check is also run
// against mutants of the real files, each with one property removed or
// changed, and must reject every one of them: a check that cannot fail is
// caught here, on every run.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { parse, parseDocument } from "yaml";
import { runWorkflowChecks } from "./lib/workflow-checks.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (file) => readFileSync(join(root, file), "utf8");
const DEPENDABOT = ".github/dependabot.yml";

/**
 * The parsed inputs every check reads. `doc` keeps the workflow's comments
 * (the action version comments, the checkout depth decision); the plain
 * object view of it is `workflow(ctx)`.
 */
const load = () => {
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

const clone = (ctx) => ({
  doc: ctx.doc.clone(),
  pkg: structuredClone(ctx.pkg),
  workspace: structuredClone(ctx.workspace),
  dependabot: structuredClone(ctx.dependabot),
});

const workflow = (ctx) => ctx.doc.toJS();

/** The jobs that each run one part of the gate, and the script each runs. */
const PARTS = {
  "gates-core-native": "pnpm gates:core-native",
  "gates-core-wasm": "pnpm gates:core-wasm",
  "gates-other": "pnpm gates:other",
};
const WORK_JOBS = Object.keys(PARTS);
const [FIRST] = WORK_JOBS;
/** The first job, whose `if:` decides whether a pull request runs (NOC-782). */
const SHOULD_RUN = "should-run";

const steps = (ctx, job = FIRST) => workflow(ctx).jobs[job]?.steps ?? [];
const stepsPath = (job = FIRST) => ["jobs", job, "steps"];
const STEPS = stepsPath();

/** The step of `job` that uses `action` (owner/name), with its index. */
const findStep = (ctx, action, job) => {
  const index = steps(ctx, job).findIndex((step) =>
    step.uses?.startsWith(`${action}@`),
  );
  assert.notEqual(index, -1, `${job}: no step uses ${action}`);
  return { index, step: steps(ctx, job)[index] };
};

/** The index of the first step of `job` that satisfies `pred`, for the mutants. */
const at = (ctx, pred, job) => {
  const index = steps(ctx, job).findIndex(pred);
  assert.notEqual(index, -1, "no step matches");
  return index;
};
const cargoStep = (ctx) =>
  at(ctx, (step) => String(step.with?.path).includes("target"));
const pnpmStep = (ctx) =>
  at(ctx, (step) => String(step.with?.key).startsWith("pnpm-"));
const checkoutStep = (ctx) =>
  at(ctx, (step) => step.uses?.startsWith("actions/checkout@"));
const runStep = (ctx, run, job) => at(ctx, (step) => step.run === run, job);

/** The comment above step `index` of `job`; the first one belongs to the sequence. */
const commentAbove = (ctx, index, job) => {
  const seq = ctx.doc.getIn(stepsPath(job), true);
  return (
    (index === 0 ? seq.commentBefore : seq.items[index].commentBefore) ?? ""
  );
};

/** Every string scalar in the parsed workflow, keys included. */
const strings = (value) =>
  typeof value === "string"
    ? [value]
    : value && typeof value === "object"
      ? Object.entries(value).flatMap(([k, v]) => [k, ...strings(v)])
      : [];

/** The cache steps of `job`, each with its `path` split into one entry per line. */
const caches = (ctx, job) =>
  steps(ctx, job)
    .filter((step) => step.uses?.startsWith("actions/cache@"))
    .map((step) => ({
      ...step,
      paths: String(step.with?.path ?? "")
        .split("\n")
        .map((path) => path.trim())
        .filter(Boolean),
    }));

/** A GitHub Actions expression, `${{ … }}`, as the workflow spells it. */
const gh = (expression) => `\${{ ${expression} }}`;
/** A group per pull request (its ref), and one per commit for every other run. */
const PER_RUN = gh(
  "github.event_name == 'pull_request' && github.ref || github.sha",
);
const PR_ONLY = gh("github.event_name == 'pull_request'");

const GATES_ARGV = [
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
const TIMEOUT_MINUTES = 75;
// The job `gates` only reads the results of the three; it never waits on
// anything that can hang.
const COLLECT_TIMEOUT_MINUTES = 5;
// `always()`: a skipped required check counts as passed, so `gates` must run,
// and fail, when a part failed, was cancelled or was skipped. It is skipped
// only when `should-run` was, on a pull request that does not run CI (a
// draft, a lower pull request of a stack; NOC-782), and then counts as passed
// on purpose.
const COLLECT = {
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
const concurrency = (job) => ({
  group: `ci-${job}-${PER_RUN}`,
  "cancel-in-progress": PR_ONLY,
});
// Each job keeps its own Cargo cache: `github.job` is the job's id. The key
// covers the root Cargo.toml, where the build profiles live, so a new or
// changed profile saves a new entry instead of building cold on every hit
// (NOC-875).
const CARGO_KEY = `cargo-${gh("runner.os")}-${gh("github.job")}-${gh("hashFiles('rust-toolchain.toml', 'Cargo.lock', 'Cargo.toml')")}`;
// Dependabot proposes updates for the SHA-pinned actions only, resolving each
// pin together with its version comment. npm and cargo are left out on
// purpose (see docs/repository.md): adding one changes this declared list.
const DEPENDABOT_UPDATES = [
  {
    "package-ecosystem": "github-actions",
    directory: "/",
    schedule: { interval: "weekly" },
  },
];
const PNPM_KEY = `pnpm-${gh("runner.os")}-${gh("hashFiles('.prototools', 'pnpm-lock.yaml')")}`;

/**
 * Each check names one rule, asserts it on the parsed files, and lists its
 * mutants: edits that break exactly that rule and that it must reject.
 */
const checks = [
  {
    // merge_group: GitHub's merge queue runs the required check `gates` on
    // each queue commit before it merges (NOC-511).
    name: "runs on pull_request, in the merge queue and on push to main, never pull_request_target",
    check: (ctx) => {
      assert.deepEqual(workflow(ctx).on, {
        pull_request: {
          types: [
            "opened",
            "synchronize",
            "reopened",
            "ready_for_review",
            "labeled",
          ],
        },
        merge_group: { types: ["checks_requested"] },
        push: { branches: ["main"] },
      });
    },
    mutants: {
      "drops merge_group": (ctx) => ctx.doc.deleteIn(["on", "merge_group"]),
      "drops ready_for_review": (ctx) =>
        ctx.doc.setIn(
          ["on", "pull_request", "types"],
          ["opened", "synchronize", "reopened", "labeled"],
        ),
      "adds pull_request_target": (ctx) =>
        ctx.doc.setIn(["on", "pull_request_target"], null),
      "drops the push trigger": (ctx) => ctx.doc.deleteIn(["on", "push"]),
      "pushes on every branch": (ctx) =>
        ctx.doc.setIn(["on", "push", "branches"], ["main", "dev"]),
    },
  },
  {
    name: "grants contents: read and nothing else",
    check: (ctx) => {
      const wf = workflow(ctx);
      assert.deepEqual(wf.permissions, { contents: "read" });
      for (const [id, job] of Object.entries(wf.jobs)) {
        assert.equal(job.permissions, undefined, `job ${id} sets permissions`);
      }
    },
    mutants: {
      "drops the permissions block": (ctx) => ctx.doc.delete("permissions"),
      "adds a write permission": (ctx) =>
        ctx.doc.setIn(["permissions", "pull-requests"], "write"),
      "grants permissions on a part": (ctx) =>
        ctx.doc.setIn(["jobs", "gates-core-wasm", "permissions"], {
          contents: "write",
        }),
    },
  },
  {
    // A job `name` would replace the id as the reported check name, and
    // branch protection and the merge queue require the check `gates`.
    name: "runs the gate in three parts and reports it as the job gates, which needs all three",
    check: (ctx) => {
      const { jobs } = workflow(ctx);
      assert.deepEqual(Object.keys(jobs), [SHOULD_RUN, ...WORK_JOBS, "gates"]);
      for (const job of WORK_JOBS) {
        assert.equal(jobs[job].needs, SHOULD_RUN, `${job} needs ${SHOULD_RUN}`);
      }
      for (const [id, job] of Object.entries(jobs)) {
        assert.equal(job.name, undefined, `the job ${id} sets a name`);
      }
      assert.deepEqual(jobs.gates, COLLECT);
    },
    mutants: {
      "renames the job gates": (ctx) => {
        const pair = ctx.doc
          .get("jobs", true)
          .items.find((item) => item.key.value === "gates");
        pair.key.value = "build";
      },
      "gives gates a display name": (ctx) =>
        ctx.doc.setIn(["jobs", "gates", "name"], "CI gates"),
      "gives a part a display name": (ctx) =>
        ctx.doc.setIn(["jobs", "gates-other", "name"], "other"),
      "adds a job": (ctx) =>
        ctx.doc.setIn(["jobs", "lint"], { "runs-on": "ubuntu-latest" }),
      "drops a part": (ctx) => ctx.doc.deleteIn(["jobs", "gates-core-wasm"]),
      "gates does not need the wasm part": (ctx) =>
        ctx.doc.setIn(
          ["jobs", "gates", "needs"],
          ["gates-core-native", "gates-other"],
        ),
      // Without always(), a failed part skips `gates`, and GitHub counts a
      // skipped required check as passed.
      "gates is skipped when a part fails": (ctx) =>
        ctx.doc.deleteIn(["jobs", "gates", "if"]),
      "gates runs, and fails, on a draft": (ctx) =>
        ctx.doc.setIn(["jobs", "gates", "if"], gh("always()")),
      "a part runs on a draft": (ctx) =>
        ctx.doc.deleteIn(["jobs", "gates-core-wasm", "needs"]),
      "gates passes whatever the parts did": (ctx) =>
        ctx.doc.setIn(["jobs", "gates", "steps", 0, "run"], "true"),
      "gates accepts a skipped part": (ctx) =>
        ctx.doc.setIn(
          ["jobs", "gates", "steps", 0, "run"],
          `jq -e 'all(.[]; . != "failure")' <<< "$RESULTS"\n`,
        ),
      "drops the gates timeout": (ctx) =>
        ctx.doc.deleteIn(["jobs", "gates", "timeout-minutes"]),
    },
  },
  {
    // The parts differ only in the script they run last, so a setup step
    // changed in one job cannot drift from the others.
    name: "the three parts set themselves up with the same steps",
    check: (ctx) => {
      const setup = (job) => steps(ctx, job).slice(0, -1);
      for (const job of WORK_JOBS) {
        assert.deepEqual(setup(job), setup(FIRST), job);
        assert.deepEqual(
          {
            ...workflow(ctx).jobs[job],
            steps: undefined,
            concurrency: undefined,
          },
          {
            ...workflow(ctx).jobs[FIRST],
            steps: undefined,
            concurrency: undefined,
          },
          job,
        );
      }
    },
    mutants: {
      "the wasm part installs without the lockfile": (ctx) =>
        ctx.doc.setIn(
          [
            ...stepsPath("gates-core-wasm"),
            runStep(ctx, "pnpm install --frozen-lockfile", "gates-core-wasm"),
            "run",
          ],
          "pnpm install",
        ),
      "the other part runs on another runner": (ctx) =>
        ctx.doc.setIn(["jobs", "gates-other", "runs-on"], "macos-latest"),
    },
  },
  {
    name: "pins every action by full commit SHA with its version as a comment",
    check: (ctx) => {
      for (const job of WORK_JOBS) {
        const seq = ctx.doc.getIn(stepsPath(job), true);
        const uses = seq.items
          .map((step) => step.get("uses", true))
          .filter(Boolean);
        assert.ok(uses.length > 0, `${job} uses no action`);
        for (const node of uses) {
          assert.match(node.value, /^[\w.-]+\/[\w.-]+@[0-9a-f]{40}$/);
          assert.match(node.comment ?? "", /^ v\d+\.\d+\.\d+$/, node.value);
        }
      }
      assert.ok(
        steps(ctx, "gates").every((step) => step.uses === undefined),
        "the job gates uses an action",
      );
    },
    mutants: {
      "pins checkout by tag": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, checkoutStep(ctx), "uses"],
          "actions/checkout@v7",
        ),
      "drops a version comment in the last part": (ctx) => {
        ctx.doc.getIn(
          [...stepsPath("gates-other"), checkoutStep(ctx), "uses"],
          true,
        ).comment = undefined;
      },
    },
  },
  {
    name: "uses no secrets",
    check: (ctx) => {
      for (const value of strings(workflow(ctx))) {
        assert.doesNotMatch(value, /secrets\.|GITHUB_TOKEN/);
      }
    },
    mutants: {
      "reads a secret": (ctx) =>
        ctx.doc.setIn([...STEPS, checkoutStep(ctx), "with"], {
          token: gh("secrets.PAT"),
        }),
      "exports GITHUB_TOKEN": (ctx) =>
        ctx.doc.setIn(["jobs", "gates", "env"], { GITHUB_TOKEN: "x" }),
    },
  },
  {
    name: "each part installs from the frozen lockfile, then runs its uncached part of the gate last",
    check: (ctx) => {
      for (const [job, script] of Object.entries(PARTS)) {
        const runs = steps(ctx, job)
          .map((step) => step.run)
          .filter(Boolean);
        const install = runs.indexOf("pnpm install --frozen-lockfile");
        assert.notEqual(install, -1, `${job}: no step installs`);
        assert.equal(runs.at(-1), script, job);
        assert.ok(install < runs.length - 1, `${job}: the gate runs first`);
        for (const run of runs) {
          assert.doesNotMatch(run, /moon ci|gates:dev|moon run/);
        }
      }
    },
    mutants: {
      "installs without the frozen lockfile": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, runStep(ctx, "pnpm install --frozen-lockfile"), "run"],
          "pnpm install",
        ),
      "runs the cached inner loop": (ctx) =>
        ctx.doc.setIn(
          [
            ...stepsPath("gates-other"),
            runStep(ctx, "pnpm gates:other", "gates-other"),
            "run",
          ],
          "pnpm gates:dev",
        ),
      "the wasm part runs the native suites": (ctx) =>
        ctx.doc.setIn(
          [
            ...stepsPath("gates-core-wasm"),
            runStep(ctx, "pnpm gates:core-wasm", "gates-core-wasm"),
            "run",
          ],
          "pnpm gates:core-native",
        ),
      "runs affected-only moon ci": (ctx) =>
        ctx.doc.addIn(STEPS, { run: "moon ci" }),
    },
  },
  {
    name: "keeps the default checkout depth and states that decision above it",
    check: (ctx) => {
      for (const job of WORK_JOBS) {
        const { index, step } = findStep(ctx, "actions/checkout", job);
        assert.equal(step.with?.["fetch-depth"], undefined, job);
        assert.match(commentAbove(ctx, index, job), /checkout depth/i, job);
      }
    },
    mutants: {
      "fetches the full history": (ctx) =>
        ctx.doc.setIn([...STEPS, checkoutStep(ctx), "with"], {
          "fetch-depth": 0,
        }),
      "drops the depth comment": (ctx) => {
        ctx.doc.getIn(STEPS, true).commentBefore = undefined;
      },
    },
  },
  {
    name: "never caches or restores moon's task cache",
    check: (ctx) => {
      for (const job of WORK_JOBS) {
        for (const cache of caches(ctx, job)) {
          for (const path of cache.paths) {
            assert.doesNotMatch(path, /(^|\/)\.moon(\/|$)/, cache.name);
          }
        }
      }
    },
    mutants: {
      "caches .moon/cache": (ctx) =>
        ctx.doc.addIn(STEPS, {
          uses: steps(ctx).find((step) =>
            step.uses?.startsWith("actions/cache@"),
          ).uses,
          with: { path: ".moon/cache", key: "moon" },
        }),
    },
  },
  {
    name: "bounds each part's Cargo target cache: its own exact key, no restore-keys fallback",
    check: (ctx) => {
      // actions/cache saves only on a key miss, so one entry holds at most
      // one build per job, toolchain, lockfile and root manifest. A restore-keys fallback
      // would seed every new entry with the previous target/ and let it grow.
      for (const job of WORK_JOBS) {
        const cargo = caches(ctx, job).filter((cache) =>
          cache.paths.includes("target"),
        );
        assert.equal(cargo.length, 1, `${job}: one step caches target/`);
        assert.equal(cargo[0].with.key, CARGO_KEY, job);
        assert.equal(cargo[0].with["restore-keys"], undefined, job);
      }
    },
    mutants: {
      "adds a restore-keys fallback": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx), "with", "restore-keys"],
          "cargo-",
        ),
      "keys on the toolchain only": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx), "with", "key"],
          `cargo-${gh("runner.os")}-${gh("github.job")}-${gh("hashFiles('rust-toolchain.toml')")}`,
        ),
      "leaves the profiles in Cargo.toml out of the key": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx), "with", "key"],
          `cargo-${gh("runner.os")}-${gh("github.job")}-${gh("hashFiles('rust-toolchain.toml', 'Cargo.lock')")}`,
        ),
      "shares one Cargo cache between the parts": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx), "with", "key"],
          `cargo-${gh("runner.os")}-${gh("hashFiles('rust-toolchain.toml', 'Cargo.lock', 'Cargo.toml')")}`,
        ),
      "caches target/ twice": (ctx) =>
        ctx.doc.addIn(STEPS, structuredClone(steps(ctx)[cargoStep(ctx)])),
    },
  },
  {
    name: "keys the pnpm store cache on .prototools and pnpm-lock.yaml",
    check: (ctx) => {
      for (const job of WORK_JOBS) {
        const store = caches(ctx, job).filter((cache) =>
          cache.with.key.startsWith("pnpm-"),
        );
        assert.equal(store.length, 1, `${job}: one pnpm store cache`);
        assert.equal(store[0].with.key, PNPM_KEY, job);
      }
    },
    mutants: {
      "keys on the lockfile only": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, pnpmStep(ctx), "with", "key"],
          `pnpm-${gh("runner.os")}-${gh("hashFiles('pnpm-lock.yaml')")}`,
        ),
    },
  },
  {
    // A hung step must not burn the free-plan Actions minutes until GitHub's
    // 6-hour default job timeout.
    name: `bounds each part at ${TIMEOUT_MINUTES} minutes`,
    check: (ctx) => {
      for (const job of WORK_JOBS) {
        assert.equal(
          workflow(ctx).jobs[job]["timeout-minutes"],
          TIMEOUT_MINUTES,
          job,
        );
      }
    },
    mutants: {
      "drops the timeout": (ctx) =>
        ctx.doc.deleteIn(["jobs", FIRST, "timeout-minutes"]),
      // 30 minutes cancelled every gate once the rich-text tasks joined it
      // (NOC-503).
      "restores the old 30-minute timeout": (ctx) =>
        ctx.doc.setIn(["jobs", "gates-core-wasm", "timeout-minutes"], 30),
      // 45 minutes cancelled a cold rebuild of the whole workspace (NOC-701).
      "restores the old 45-minute timeout": (ctx) =>
        ctx.doc.setIn(["jobs", "gates-other", "timeout-minutes"], 45),
    },
  },
  {
    // Superseded pull-request runs are cancelled; every push to main runs to
    // the end. A shared group would still cancel a *pending* main run when
    // the next push queues behind it, so push runs get a group of their own
    // per commit, and so does each merge-queue commit, so no queue run is
    // cancelled either. The groups sit on the jobs, one per job (NOC-782):
    // a run whose jobs are all skipped then cancels no run in progress.
    name: "cancels superseded pull-request runs only, never a run on main",
    check: (ctx) => {
      const wf = workflow(ctx);
      assert.equal(wf.concurrency, undefined, "concurrency on the workflow");
      for (const job of WORK_JOBS) {
        assert.deepEqual(wf.jobs[job].concurrency, concurrency(job), job);
      }
      assert.deepEqual(wf.jobs.gates.concurrency, concurrency("gates"));
    },
    mutants: {
      "concurrency on the workflow": (ctx) =>
        ctx.doc.set("concurrency", concurrency("all")),
      "drops a part's concurrency": (ctx) =>
        ctx.doc.deleteIn(["jobs", "gates-other", "concurrency"]),
      "always cancels": (ctx) =>
        ctx.doc.setIn(
          ["jobs", "gates-core-native", "concurrency", "cancel-in-progress"],
          true,
        ),
      "shares one group per ref, main included": (ctx) =>
        ctx.doc.setIn(
          ["jobs", "gates-core-native", "concurrency", "group"],
          `ci-gates-core-native-${gh("github.ref")}`,
        ),
      "two parts share a group": (ctx) =>
        ctx.doc.setIn(
          ["jobs", "gates-core-wasm", "concurrency", "group"],
          concurrency(FIRST).group,
        ),
    },
  },
  {
    // `moon exec` queries changed files on every run, even with --force. In a
    // pull request it takes the base from GITHUB_BASE_REF (`main`), which a
    // shallow checkout does not contain; --base HEAD --head HEAD keeps that
    // query resolvable. --on-failure continue gives every gate a result.
    name: "pnpm gates forces every task, diffs HEAD against itself and continues past failures",
    check: (ctx) => {
      assert.deepEqual(ctx.pkg.scripts.gates.split(/\s+/), GATES_ARGV);
    },
    mutants: {
      "stops at the first failure": (ctx) => {
        ctx.pkg.scripts.gates = ctx.pkg.scripts.gates.replace(
          " --on-failure continue",
          "",
        );
      },
      "bails on failure": (ctx) => {
        ctx.pkg.scripts.gates = ctx.pkg.scripts.gates.replace(
          "continue",
          "bail",
        );
      },
      "reads the task cache": (ctx) => {
        ctx.pkg.scripts.gates = ctx.pkg.scripts.gates.replace(" --force", "");
      },
      "selects affected tasks": (ctx) => {
        ctx.pkg.scripts.gates += " --affected";
      },
      "diffs against main": (ctx) => {
        ctx.pkg.scripts.gates = ctx.pkg.scripts.gates.replace(
          "--base HEAD",
          "--base main",
        );
      },
    },
  },
  {
    name: "pnpm build scripts stay an explicit, empty allow-list",
    check: (ctx) => {
      assert.deepEqual(ctx.workspace.onlyBuiltDependencies, []);
      assert.equal(ctx.workspace.dangerouslyAllowAllBuilds, undefined);
      // pnpm 12 records a denied build script in allowBuilds; none is allowed.
      for (const [name, allowed] of Object.entries(
        ctx.workspace.allowBuilds ?? {},
      )) {
        assert.equal(allowed, false, `allowBuilds lets ${name} run its script`);
      }
    },
    mutants: {
      "drops the allow-list": (ctx) => {
        delete ctx.workspace.onlyBuiltDependencies;
      },
      "allows a build script": (ctx) => {
        ctx.workspace.onlyBuiltDependencies.push("esbuild");
      },
      "allows every build script": (ctx) => {
        ctx.workspace.dangerouslyAllowAllBuilds = true;
      },
      "allows a build script through allowBuilds": (ctx) => {
        ctx.workspace.allowBuilds = { esbuild: true };
      },
    },
  },
  {
    name: "Dependabot keeps the action pins current, weekly, and nothing else",
    check: (ctx) => {
      assert.ok(ctx.dependabot, `${DEPENDABOT} is missing`);
      assert.equal(ctx.dependabot.version, 2);
      assert.deepEqual(ctx.dependabot.updates, DEPENDABOT_UPDATES);
    },
    mutants: {
      "has no dependabot.yml": (ctx) => {
        ctx.dependabot = null;
      },
      "uses config version 1": (ctx) => {
        ctx.dependabot.version = 1;
      },
      "drops the github-actions ecosystem": (ctx) => {
        ctx.dependabot.updates = [];
      },
      "checks monthly": (ctx) => {
        ctx.dependabot.updates[0].schedule.interval = "monthly";
      },
      "watches a subdirectory only": (ctx) => {
        ctx.dependabot.updates[0].directory = "/.github/workflows";
      },
      "adds the npm ecosystem": (ctx) => {
        ctx.dependabot.updates.push({
          "package-ecosystem": "npm",
          directory: "/",
          schedule: { interval: "weekly" },
        });
      },
      "adds the cargo ecosystem": (ctx) => {
        ctx.dependabot.updates.push({
          "package-ecosystem": "cargo",
          directory: "/",
          schedule: { interval: "weekly" },
        });
      },
    },
  },
];

runWorkflowChecks({ files: load(), clone, checks });
