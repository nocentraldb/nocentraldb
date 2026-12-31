// When the pull request workflows run (NOC-782, the CI part of the owner's
// option C on NOC-780). Every workflow with a `pull_request` trigger runs on
// opened, synchronize, reopened, ready_for_review and labeled; changes.yml
// also on edited, for the body it reads, and on unlabeled, for the
// skip-changes label it reads. A job-level `if:` on the first job, which
// every other job needs, lets a pull request run only when it carries the
// label `ci`, or is not a draft and is outside any stack or the top of its
// stack. Pushes to main, the merge queue and a dispatch always run.
//
// The hard rule (pm, NOC-782): the repository has no merge queue, and its
// ruleset requires `gates` and `changes`, so a required check that turned
// green by skipping work would let broken code merge. On a pull request that
// can be merged (not a draft, outside any stack or the top of it) every
// event the workflow listens to therefore runs every job: a label other than
// `ci`, and an edited body, run as a push does. Only a draft or a lower pull
// request of a stack skips, which cannot be merged.
//
// The test does not compare the `if:` text. It runs every job's `if:`
// (scripts/lib/gh-expression.mjs) against a pull request in each state and
// against the other events, and follows `needs` as GitHub does: a job whose
// need did not run is skipped unless its `if:` calls a status function.
// A job-level `if:` is used, never a workflow-level `paths:` filter for this,
// because a required check whose job is skipped counts as passed, while one
// whose workflow never starts stays pending (`gates`, `changes`).
//
// One workflow is not a check and stays outside this rule: format-label.yml
// (NOC-835, on pull_request since NOC-870) sets the label `format` on every
// pull request, a draft and a lower pull request of a stack included, since
// every pull request opens as a draft and the owner should see a format
// change from its first push. It runs on opened, synchronize and reopened,
// the events that change the diff, and is bounded to 5 minutes.
//
// Concurrency sits on the jobs, not on the workflow: a run whose jobs are
// all skipped (a draft push) then joins no group and cancels no run in
// progress on the same pull request.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";
import { evaluate, truthy } from "./lib/gh-expression.mjs";

const dir = join(
  dirname(fileURLToPath(import.meta.url)),
  "../.github/workflows",
);
const workflows = Object.fromEntries(
  readdirSync(dir)
    .filter((file) => file.endsWith(".yml"))
    .map((file) => [file, parse(readFileSync(join(dir, file), "utf8"))]),
);

/** The jobs that run on a pull request that is ready and outside a stack. */
const PR_JOBS = {
  "aws-emulator.yml": ["coverage"],
  "browser-storage.yml": ["probe"],
  "browser-view.yml": ["should-run", "view", "long"],
  "changes.yml": ["changes"],
  "linux-secret-service.yml": ["secret-service"],
  "macos-keychain.yml": ["keychain"],
  "ci.yml": [
    "should-run",
    "gates-core-native",
    "gates-core-wasm",
    "gates-other",
    "gates",
  ],
  "relay-deploy.yml": ["build"],
  "tauri-build-image.yml": ["check"],
  "tauri.yml": ["plugin"],
};
const PR_WORKFLOWS = Object.keys(PR_JOBS);

/** Pull request workflows outside the rule, with the job each always runs. */
const UNGATED_JOBS = { "format-label.yml": ["format-label"] };
const UNGATED_TYPES = ["opened", "synchronize", "reopened"];

/** The jobs other events run, which the pull request condition leaves alone. */
const OTHER_EVENTS = {
  push: {
    "ci.yml": PR_JOBS["ci.yml"],
    "linux-secret-service.yml": ["secret-service"],
    "macos-keychain.yml": ["keychain"],
    "relay-deploy.yml": ["build", "supersede", "deploy"],
    "tauri-build-image.yml": ["publish"],
    "tauri.yml": ["plugin"],
  },
  merge_group: {
    "ci.yml": PR_JOBS["ci.yml"],
    "changes.yml": ["changes"],
  },
  workflow_dispatch: {
    "aws-emulator.yml": ["coverage"],
    "browser-storage.yml": ["probe"],
    "browser-view.yml": PR_JOBS["browser-view.yml"],
    "linux-secret-service.yml": ["secret-service"],
    "macos-keychain.yml": ["keychain"],
    "tauri-build-image.yml": ["publish"],
    "tauri.yml": ["plugin"],
  },
};

const TYPES = [
  "opened",
  "synchronize",
  "reopened",
  "ready_for_review",
  "labeled",
];
const CHANGES_TYPES = [...TYPES, "edited", "unlabeled"];

/** A pull_request event's github context. */
const pr = ({
  action = "synchronize",
  draft = false,
  labels = [],
  label,
  stack,
} = {}) => ({
  event_name: "pull_request",
  ref: "refs/pull/7/merge",
  sha: "1111111",
  event: {
    action,
    ...(label === undefined ? {} : { label: { name: label } }),
    pull_request: {
      draft,
      labels: [
        ...labels,
        ...(label === undefined || action === "unlabeled" ? [] : [label]),
      ].map((name) => ({ name })),
      ...(stack === undefined ? {} : { stack }),
    },
  },
});

const other = (event_name) => ({
  event_name,
  ref:
    event_name === "merge_group"
      ? "refs/heads/gh-readonly-queue/main/pr-7-1111111"
      : "refs/heads/main",
  sha: "2222222",
  event: {},
});

const STATUS_FUNCTION = /\b(?:success|failure|cancelled|always)\s*\(/;
const unwrap = (source) =>
  String(source)
    .trim()
    .replace(/^\$\{\{([\s\S]*)\}\}$/, "$1");

/** Runs `source` as GitHub runs an `if:`: success() && (source) by default. */
const runsIf = (source, context, status) => {
  const inner = source === undefined ? "success()" : unwrap(source);
  const expression = STATUS_FUNCTION.test(inner)
    ? inner
    : `success() && (${inner})`;
  return truthy(evaluate(expression, context, { status }));
};

/** The ids of the jobs of `file` that run for the event `github`. */
function jobsThatRun(file, github) {
  const { jobs } = workflows[file];
  const ran = new Map();
  const visit = (id) => {
    if (ran.has(id)) return ran.get(id);
    const job = jobs[id];
    assert.ok(job, `${file}: no job ${id}`);
    const needs = [job.needs ?? []].flat();
    const results = Object.fromEntries(
      needs.map((need) => [
        need,
        { result: visit(need) ? "success" : "skipped" },
      ]),
    );
    const status = needs.every((need) => ran.get(need)) ? "success" : "skipped";
    const runs = runsIf(job.if, { github, needs: results }, status);
    ran.set(id, runs);
    return runs;
  };
  return Object.keys(jobs).filter(visit);
}

const each = (fn) => {
  for (const file of PR_WORKFLOWS) fn(file);
};

test("exactly these workflows run on pull requests", () => {
  const withPr = Object.entries(workflows)
    .filter(([, workflow]) => "pull_request" in (workflow.on ?? {}))
    .map(([file]) => file)
    .sort();
  assert.deepEqual(
    withPr,
    [...PR_WORKFLOWS, ...Object.keys(UNGATED_JOBS)].sort(),
  );
});

test("format-label runs on every pull request, a draft and a lower one of a stack too", () => {
  for (const [file, jobs] of Object.entries(UNGATED_JOBS)) {
    assert.deepEqual(
      [...workflows[file].on.pull_request.types].sort(),
      [...UNGATED_TYPES].sort(),
      file,
    );
    for (const state of [
      {},
      { draft: true },
      { stack: { position: 1, size: 3 } },
    ]) {
      for (const action of UNGATED_TYPES) {
        assert.deepEqual(
          jobsThatRun(file, pr({ ...state, action })),
          jobs,
          `${file} ${action} ${JSON.stringify(state)}`,
        );
      }
    }
  }
});

test("each runs on the pull request types the condition reads", () => {
  each((file) => {
    const expected = file === "changes.yml" ? CHANGES_TYPES : TYPES;
    assert.deepEqual(
      [...(workflows[file].on.pull_request?.types ?? [])].sort(),
      [...expected].sort(),
      file,
    );
  });
});

/** Every event `file` listens to, with a label for labeled and unlabeled. */
const events = (file, state) =>
  workflows[file].on.pull_request.types.flatMap((action) =>
    action === "labeled" || action === "unlabeled"
      ? ["bug", "ci", "skip-changes"].map((label) =>
          pr({ ...state, action, label }),
        )
      : [pr({ ...state, action })],
  );
const describe = (event) =>
  `${event.event.action} ${event.event.label?.name ?? ""}`.trim();

test("a pull request that can be merged runs every job on every event", () => {
  for (const state of [{}, { stack: { position: 3, size: 3 } }]) {
    each((file) => {
      for (const event of events(file, state)) {
        assert.deepEqual(
          jobsThatRun(file, event),
          PR_JOBS[file],
          `${file} ${describe(event)} ${JSON.stringify(state)}`,
        );
      }
    });
  }
});

test("a draft without the label ci runs no job, whatever the event", () => {
  each((file) => {
    for (const event of events(file, { draft: true })) {
      if (event.event.label?.name === "ci" && event.event.action === "labeled")
        continue;
      assert.deepEqual(
        jobsThatRun(file, event),
        [],
        `${file} ${describe(event)}`,
      );
    }
  });
});

test("the label ci runs a draft and a lower pull request of a stack", () => {
  const lower = { position: 1, size: 3 };
  each((file) => {
    for (const event of [
      pr({ draft: true, labels: ["ci"] }),
      pr({ stack: lower, labels: ["ci"] }),
      pr({ action: "labeled", label: "ci", draft: true }),
    ]) {
      assert.deepEqual(jobsThatRun(file, event), PR_JOBS[file], file);
    }
  });
});

test("in a stack, only the top pull request runs", () => {
  each((file) => {
    for (const position of [1, 2]) {
      const stack = { position, size: 3 };
      assert.deepEqual(
        jobsThatRun(file, pr({ stack })),
        [],
        `${file} ${position}`,
      );
    }
    assert.deepEqual(
      jobsThatRun(file, pr({ stack: { position: 3, size: 3 } })),
      PR_JOBS[file],
      file,
    );
  });
});

test("pushes to main, the merge queue and a dispatch run as before", () => {
  for (const [event, expected] of Object.entries(OTHER_EVENTS)) {
    for (const [file, workflow] of Object.entries(workflows)) {
      if (!(event in (workflow.on ?? {}))) continue;
      if (!(file in expected)) continue;
      assert.deepEqual(
        jobsThatRun(file, other(event)),
        expected[file],
        `${file} ${event}`,
      );
    }
    for (const file of Object.keys(expected)) {
      assert.ok(event in workflows[file].on, `${file} runs on ${event}`);
    }
  }
});

/** The names of the steps of changes.yml's job that run for `github`. */
function changesSteps(github) {
  const { steps } = workflows["changes.yml"].jobs.changes;
  const context = { github, steps: {} };
  const ran = [];
  for (const step of steps) {
    const runs = runsIf(step.if, context, "success");
    const name = step.name ?? step.uses?.split("@")[0] ?? step.run;
    if (step.id) {
      const outcome = runs ? "success" : "skipped";
      context.steps[step.id] = { outcome, conclusion: outcome, outputs: {} };
    }
    if (runs) ran.push(name);
  }
  return ran;
}

test("editing the body of a ready pull request runs the whole changes check", () => {
  assert.deepEqual(changesSteps(pr({ action: "edited" })), changesSteps(pr()));
});

test("a push to a ready pull request runs the whole changes check", () => {
  const ran = changesSteps(pr());
  for (const name of [
    "Base for the Rust API",
    "TypeScript API against the base",
    "Required fragment",
    "RFC history",
    "Test changes",
  ]) {
    assert.ok(ran.includes(name), name);
  }
});

/** Every combination of a job's matrix, or one empty one. */
function matrices(job) {
  const matrix = job.strategy?.matrix ?? {};
  return Object.entries(matrix).reduce(
    (combos, [key, values]) =>
      combos.flatMap((combo) =>
        [values].flat().map((value) => ({ ...combo, [key]: value })),
      ),
    [{}],
  );
}

/** A concurrency group with its expressions filled in, as GitHub does. */
const group = (job, github, matrix) =>
  String(job.concurrency.group).replace(/\$\{\{([\s\S]*?)\}\}/g, (_, source) =>
    String(evaluate(source, { github, matrix }) ?? ""),
  );

test("concurrency sits on the jobs, not on the workflow", () => {
  each((file) => {
    assert.equal(
      workflows[file].concurrency,
      undefined,
      `${file}: workflow concurrency`,
    );
  });
});

test("each job that does the work cancels only its own superseded run", () => {
  const seen = new Map();
  each((file) => {
    for (const id of PR_JOBS[file]) {
      if (id === "should-run") continue;
      const job = workflows[file].jobs[id];
      assert.ok(job.concurrency, `${file} ${id}: no concurrency`);
      assert.equal(
        truthy(
          evaluate(unwrap(job.concurrency["cancel-in-progress"]), {
            github: pr(),
          }),
        ),
        true,
        `${file} ${id}: a pull request run is cancelled by the next`,
      );
      for (const matrix of matrices(job)) {
        const name = group(job, pr(), matrix);
        assert.ok(
          !seen.has(name),
          `${file} ${id}: group ${name} also used by ${seen.get(name)}`,
        );
        seen.set(name, `${file} ${id}`);
      }
    }
  });
});
