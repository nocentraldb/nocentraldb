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
import {
  COLLECT,
  checkoutStep,
  clone,
  commentAbove,
  concurrency,
  DEPENDABOT,
  DEPENDABOT_UPDATES,
  FIRST,
  findStep,
  GATES_ARGV,
  gh,
  LAST_RUNS,
  load,
  NODE_24,
  PARTS,
  runStep,
  SHOULD_RUN,
  STEPS,
  steps,
  stepsPath,
  strings,
  TIMEOUT_MINUTES,
  WORK_JOBS,
  workflow,
} from "./lib/ci-workflow.mjs";
import { runWorkflowChecks } from "./lib/workflow-checks.mjs";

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
    // The parts differ only in the script of their part of the gate, so a
    // setup step, or the Cargo cache save after the gate, changed in one job
    // cannot drift from the others.
    name: "the three parts set themselves up with the same steps",
    check: (ctx) => {
      const setup = (job) =>
        steps(ctx, job).filter((step) => !LAST_RUNS[job].includes(step.run));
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
      "the wasm part adds a step after its gate": (ctx) =>
        ctx.doc.addIn(stepsPath("gates-core-wasm"), { run: "true" }),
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
          // owner/name, or owner/name/path for an action in a subdirectory
          // such as actions/cache/restore, at a full commit SHA.
          assert.match(
            node.value,
            /^[\w.-]+\/[\w.-]+(?:\/[\w.-]+)*@[0-9a-f]{40}$/,
          );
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
      "pins an action in a subdirectory by tag": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, checkoutStep(ctx), "uses"],
          "actions/cache/restore@v6",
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
    // gates-other runs two suites once more on Node 24, the oldest version
    // users may have, on what its part of the gate built (NOC-1092).
    name: "each part installs from the frozen lockfile, then runs its uncached part of the gate last, and gates-other the Node 24 tests after it",
    check: (ctx) => {
      for (const [job, script] of Object.entries(PARTS)) {
        const runs = steps(ctx, job)
          .map((step) => step.run)
          .filter(Boolean);
        const install = runs.indexOf("pnpm install --frozen-lockfile");
        assert.notEqual(install, -1, `${job}: no step installs`);
        const last = LAST_RUNS[job];
        assert.deepEqual(runs.slice(-last.length), last, job);
        assert.ok(
          install < runs.indexOf(script),
          `${job}: the gate runs first`,
        );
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
      "drops the Node 24 tests": (ctx) =>
        ctx.doc.deleteIn([
          ...stepsPath("gates-other"),
          runStep(ctx, NODE_24, "gates-other"),
        ]),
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
