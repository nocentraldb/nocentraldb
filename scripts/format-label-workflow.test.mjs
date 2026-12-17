// Asserts .github/workflows/format-label.yml (NOC-835): it gives a pull
// request that changes a storage or wire format the label `format`, and takes
// the label away when it no longer does, so the owner sees format changes
// among the pull requests he approves. The `changes` check fails a pull
// request whose label and format changes disagree.
//
// It runs on pull_request, like every other workflow (NOC-870): GitHub blocks
// pull_request_target on public repositories by default. A fork's pull
// request gets a read-only token there, so its label is set by hand. The
// workflow may still write a label on the repository's own pull requests,
// and is held to:
//
// - it checks out the base commit only, never the pull request's code, and
//   runs only the base's scripts/check-format-files.mjs, with node and no
//   install, on the diff text it reads through the API;
// - it uses no secret but the workflow's token, and its only write
//   permission is `pull-requests: write`;
// - it touches no label but `format`, and fails with an error that says to
//   set it by hand when its token may not write;
// - it refuses a diff over a size bound instead of reading it.
//
// Every action is pinned by SHA. Each check also rejects its mutants
// (scripts/lib/workflow-checks.mjs).
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  chmodSync,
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
import { parseDocument } from "yaml";
import { runWorkflowChecks } from "./lib/workflow-checks.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const FILE = ".github/workflows/format-label.yml";

const load = () => {
  const doc = parseDocument(readFileSync(join(root, FILE), "utf8"));
  assert.deepEqual(doc.errors, [], `${FILE} does not parse`);
  return { doc };
};
const clone = (ctx) => ({ doc: ctx.doc.clone() });
const workflow = (ctx) => ctx.doc.toJS();
const JOB = ["jobs", "format-label"];
const STEPS = [...JOB, "steps"];
const job = (ctx) => {
  const found = workflow(ctx).jobs?.["format-label"];
  assert.ok(found, `${FILE} has no job format-label`);
  return found;
};
const steps = (ctx) => job(ctx).steps ?? [];
const at = (ctx, pred) => {
  const index = steps(ctx).findIndex(pred);
  assert.notEqual(index, -1, "no step matches");
  return index;
};
const checkoutStep = (ctx) =>
  at(ctx, (s) => String(s.uses).startsWith("actions/checkout@"));
const diffStep = (ctx) => at(ctx, (s) => s.id === "diff");
const labelStep = (ctx) => at(ctx, (s) => s.id === "label");

/** A GitHub Actions expression, `${{ … }}`, as the workflow spells it. */
const gh = (expression) => `\${{ ${expression} }}`;

/** At most 10 MiB of diff; a larger one is refused, not read. */
const LIMIT = 10485760;
const DIFF_ENV = {
  GH_TOKEN: gh("github.token"),
  NUMBER: gh("github.event.pull_request.number"),
};
const DIFF_RUN = `gh api "repos/$GITHUB_REPOSITORY/pulls/$NUMBER" -H "Accept: application/vnd.github.diff" > "$RUNNER_TEMP/pr.diff"
size=$(wc -c < "$RUNNER_TEMP/pr.diff")
if [ "$size" -gt ${LIMIT} ]; then
  echo "::error title=format label::the pull request's diff is larger than ${LIMIT} bytes; set or remove the label format by hand"
  exit 1
fi
`;
const LABEL_ENV = {
  GH_TOKEN: gh("github.token"),
  NUMBER: gh("github.event.pull_request.number"),
  HAS: gh("contains(github.event.pull_request.labels.*.name, 'format')"),
};
const READ_ONLY = `echo "::error title=format label::the label format could not be changed; a fork's pull request gets a read-only token, so a maintainer sets or removes the label format by hand"`;
const LABEL_RUN = `needs=$(node scripts/check-format-files.mjs --diff-file "$RUNNER_TEMP/pr.diff" --needs-label)
if [ "$needs" = true ] && [ "$HAS" != true ]; then
  gh api -X POST "repos/$GITHUB_REPOSITORY/issues/$NUMBER/labels" -f "labels[]=format" || { ${READ_ONLY}; exit 1; }
fi
if [ "$needs" = false ] && [ "$HAS" = true ]; then
  gh api -X DELETE "repos/$GITHUB_REPOSITORY/issues/$NUMBER/labels/format" || { ${READ_ONLY}; exit 1; }
fi
`;

runWorkflowChecks({
  files: load(),
  clone,
  checks: [
    {
      name: "runs on pull_request when the pull request's code changes, and on nothing else",
      check: (ctx) => {
        assert.deepEqual(workflow(ctx).on, {
          pull_request: { types: ["opened", "synchronize", "reopened"] },
        });
      },
      mutants: {
        "also on pull_request_target": (ctx) =>
          ctx.doc.setIn(["on", "pull_request_target"], null),
        "also on labeled": (ctx) =>
          ctx.doc.setIn(
            ["on", "pull_request", "types"],
            ["opened", "synchronize", "reopened", "labeled"],
          ),
      },
    },
    {
      name: "may write pull requests and read contents, nothing else, on the workflow alone",
      check: (ctx) => {
        assert.deepEqual(workflow(ctx).permissions, {
          contents: "read",
          "pull-requests": "write",
        });
        assert.equal(job(ctx).permissions, undefined);
      },
      mutants: {
        "may write issues": (ctx) =>
          ctx.doc.setIn(["permissions", "issues"], "write"),
        "may write contents": (ctx) =>
          ctx.doc.setIn(["permissions", "contents"], "write"),
        "takes the default permissions": (ctx) =>
          ctx.doc.deleteIn(["permissions"]),
        "widens them on the job": (ctx) =>
          ctx.doc.setIn([...JOB, "permissions"], { actions: "write" }),
      },
    },
    {
      name: "checks out the base commit only, without keeping the token",
      check: (ctx) => {
        const index = checkoutStep(ctx);
        assert.equal(index, 0, "the checkout is not the first step");
        assert.deepEqual(steps(ctx)[index].with, {
          ref: gh("github.event.pull_request.base.sha"),
          "persist-credentials": false,
        });
        const text = ctx.doc.toString();
        assert.doesNotMatch(text, /pull_request\.head|head_ref|refs\/pull/);
        for (const step of steps(ctx).slice(1)) {
          assert.equal(step.uses, undefined, "a step runs an action");
          assert.doesNotMatch(String(step.run), /\bgit\s+(fetch|checkout)/);
        }
      },
      mutants: {
        "checks out the event's merge ref": (ctx) =>
          ctx.doc.deleteIn([...STEPS, checkoutStep(ctx), "with", "ref"]),
        "checks out the head": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, checkoutStep(ctx), "with", "ref"],
            gh("github.event.pull_request.head.sha"),
          ),
        "checks out the pull request's ref": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, checkoutStep(ctx), "with", "ref"],
            gh("format('refs/pull/{0}/merge', github.event.number)"),
          ),
        "keeps the token in git": (ctx) =>
          ctx.doc.deleteIn([
            ...STEPS,
            checkoutStep(ctx),
            "with",
            "persist-credentials",
          ]),
        "fetches the head": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, diffStep(ctx), "run"],
            `git fetch origin "pull/$NUMBER/head"\n${DIFF_RUN}`,
          ),
        "installs the dependencies": (ctx) =>
          ctx.doc.getIn(STEPS).add({ uses: "pnpm/action-setup@v4" }),
      },
    },
    {
      name: "reads the diff through the API with the workflow's token, refusing one over the bound",
      check: (ctx) => {
        const step = steps(ctx)[diffStep(ctx)];
        assert.deepEqual(step.env, DIFF_ENV);
        assert.equal(step.run, DIFF_RUN);
        assert.doesNotMatch(ctx.doc.toString(), /secrets\./);
      },
      mutants: {
        "reads any size": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, diffStep(ctx), "run"],
            DIFF_RUN.replace(/size=[\s\S]*$/, ""),
          ),
        "a larger bound": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, diffStep(ctx), "run"],
            DIFF_RUN.replaceAll(String(LIMIT), String(LIMIT * 10)),
          ),
        "uses a stored secret": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, diffStep(ctx), "env", "GH_TOKEN"],
            gh("secrets.LABEL_TOKEN"),
          ),
      },
    },
    {
      name: "sets or removes the label format alone, from the base's check on the diff",
      check: (ctx) => {
        const index = labelStep(ctx);
        assert.ok(diffStep(ctx) < index, "the label is set before the diff");
        const step = steps(ctx)[index];
        assert.deepEqual(step.env, LABEL_ENV);
        assert.equal(step.run, LABEL_RUN);
      },
      mutants: {
        "sets another label": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, labelStep(ctx), "run"],
            LABEL_RUN.replace("labels[]=format", "labels[]=ci"),
          ),
        "replaces every label": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, labelStep(ctx), "run"],
            LABEL_RUN.replace("-X POST", "-X PUT"),
          ),
        "never removes the label": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, labelStep(ctx), "run"],
            LABEL_RUN.replace(/if \[ "\$needs" = false[\s\S]*$/, ""),
          ),
        "runs before the diff": (ctx) => {
          const list = ctx.doc.getIn(STEPS);
          const step = list.items.splice(labelStep(ctx), 1)[0];
          list.items.splice(diffStep(ctx), 0, step);
        },
      },
    },
    {
      name: "pins every action by full commit SHA, and is bounded in time and per pull request",
      check: (ctx) => {
        for (const step of steps(ctx)) {
          if (step.uses) assert.match(step.uses, /@[0-9a-f]{40}$/, step.uses);
        }
        assert.equal(job(ctx)["timeout-minutes"], 5);
        assert.deepEqual(job(ctx).concurrency, {
          group: `format-label-${gh("github.event.pull_request.number")}`,
          "cancel-in-progress": true,
        });
      },
      mutants: {
        "a tag instead of a SHA": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, checkoutStep(ctx), "uses"],
            "actions/checkout@v7",
          ),
        "unbounded in time": (ctx) =>
          ctx.doc.deleteIn([...JOB, "timeout-minutes"]),
        "two runs at once": (ctx) => ctx.doc.deleteIn([...JOB, "concurrency"]),
      },
    },
  ],
});

/**
 * Runs the label step's script from the repository root on `diff`, with a
 * fake `gh` that records each call; returns its status and the calls.
 */
const runLabel = (t, diff, has, { refuse = false } = {}) => {
  const temp = mkdtempSync(join(tmpdir(), "format-label-"));
  t.after(() => rmSync(temp, { recursive: true, force: true }));
  writeFileSync(join(temp, "pr.diff"), diff);
  const bin = join(temp, "bin");
  mkdirSync(bin);
  writeFileSync(
    join(bin, "gh"),
    `#!/bin/bash\nprintf '%s\\n' "$*" >> "${join(temp, "calls")}"\n${refuse ? "echo 'HTTP 403: Resource not accessible by integration' >&2\nexit 1\n" : ""}`,
  );
  chmodSync(join(bin, "gh"), 0o755);
  writeFileSync(join(temp, "calls"), "");
  const step = load()
    .doc.toJS()
    .jobs["format-label"].steps.find((s) => s.id === "label");
  const result = spawnSync(
    "bash",
    ["--noprofile", "--norc", "-eo", "pipefail", "-c", step.run],
    {
      cwd: root,
      encoding: "utf8",
      env: {
        PATH: `${bin}:${process.env.PATH}`,
        RUNNER_TEMP: temp,
        GITHUB_REPOSITORY: "nocentraldb/nocentraldb",
        GH_TOKEN: "a-token",
        NUMBER: "7",
        HAS: has ? "true" : "false",
      },
    },
  );
  return {
    status: result.status,
    stdout: result.stdout,
    stderr: result.stderr,
    calls: readFileSync(join(temp, "calls"), "utf8").trim(),
  };
};

const diffOf = (path) =>
  `diff --git a/${path} b/${path}\n--- a/${path}\n+++ b/${path}\n@@ -1 +1 @@\n-a\n+b\n`;
const FORMAT_DIFF = diffOf("crates/ncdb-relay/src/sqlite/schema.rs");
const OTHER_DIFF = diffOf("docs/a.md");

test("the label step adds format to a pull request with a format change", (t) => {
  const run = runLabel(t, FORMAT_DIFF, false);
  assert.equal(run.status, 0, run.stderr);
  assert.equal(
    run.calls,
    "api -X POST repos/nocentraldb/nocentraldb/issues/7/labels -f labels[]=format",
  );
});

test("the label step removes format from a pull request without one", (t) => {
  const run = runLabel(t, OTHER_DIFF, true);
  assert.equal(run.status, 0, run.stderr);
  assert.equal(
    run.calls,
    "api -X DELETE repos/nocentraldb/nocentraldb/issues/7/labels/format",
  );
});

test("the label step changes nothing when the label already agrees", (t) => {
  for (const [diff, has] of [
    [FORMAT_DIFF, true],
    [OTHER_DIFF, false],
  ]) {
    const run = runLabel(t, diff, has);
    assert.equal(run.status, 0, run.stderr);
    assert.equal(run.calls, "");
  }
});

test("the label step fails with a clear error when the token may not write, as on a fork's pull request", (t) => {
  for (const [diff, has] of [
    [FORMAT_DIFF, false],
    [OTHER_DIFF, true],
  ]) {
    const run = runLabel(t, diff, has, { refuse: true });
    assert.equal(run.status, 1, run.stderr);
    assert.match(
      run.stdout,
      /^::error title=format label::the label format could not be changed; a fork's pull request gets a read-only token, so a maintainer sets or removes the label format by hand$/m,
    );
  }
});

test("the label step adds format to a pull request that adds a new format file to the list (NOC-959)", (t) => {
  const added = "crates/ncdb-core/src/stored_file/sealed.rs";
  const diff = [
    `diff --git a/${added} b/${added}`,
    "new file mode 100644",
    "--- /dev/null",
    `+++ b/${added}`,
    "@@ -0,0 +1 @@",
    "+pub const FORMAT: u8 = 1;",
    "diff --git a/scripts/lib/format-files.mjs b/scripts/lib/format-files.mjs",
    "--- a/scripts/lib/format-files.mjs",
    "+++ b/scripts/lib/format-files.mjs",
    "@@ -90,0 +91 @@",
    `+  "${added}",`,
    "",
  ].join("\n");
  const run = runLabel(t, diff, false);
  assert.equal(run.status, 0, run.stderr);
  assert.equal(
    run.calls,
    "api -X POST repos/nocentraldb/nocentraldb/issues/7/labels -f labels[]=format",
  );
});
