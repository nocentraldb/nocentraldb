// The `changes` check runs the RFC History check (NOC-517): a pull request
// that changes an RFC adds a decision file whose topics name it, or its body
// gives `RFC-change: <reason>` (scripts/check-rfc-history.mjs). The body is
// part of the input, so the check runs again when the body is edited
// (`edited`). On a pull request the step writes the event's body to a file;
// in the merge queue, which carries no pull request, the step `pr` fetches
// the body through the API. The first half asserts the steps by structure,
// each check with its mutants; the second runs them on a pull request and
// on a merge queue's commit.
import assert from "node:assert/strict";
import {
  chmodSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { parseDocument } from "yaml";
import { packageRepo, root, runStep, step } from "./lib/changes-fixture.mjs";
import { runWorkflowChecks } from "./lib/workflow-checks.mjs";

const gh = (expression) => `\${{ ${expression} }}`;
const STEPS = ["jobs", "changes", "steps"];

const load = () => {
  const doc = parseDocument(
    readFileSync(join(root, ".github/workflows/changes.yml"), "utf8"),
  );
  assert.deepEqual(doc.errors, [], "changes.yml does not parse");
  return { doc };
};
const steps = (ctx) => ctx.doc.toJS().jobs?.changes?.steps ?? [];
const indexOf = (ctx, pred) => {
  const index = steps(ctx).findIndex(pred);
  assert.notEqual(index, -1, "no step matches");
  return index;
};
const rfcIndex = (ctx) =>
  indexOf(ctx, (s) => String(s.run).includes("check-rfc-history.mjs"));
const prIndex = (ctx) => indexOf(ctx, (s) => s.id === "pr");
const testChangesIndex = (ctx) =>
  indexOf(ctx, (s) => String(s.run).includes("check-test-changes.mjs"));

const BODY_FILE = '"$RUNNER_TEMP/pr-body.md"';
const FETCH_BODY = `gh api "repos/$GITHUB_REPOSITORY/pulls/$number" --jq '.body // ""' > ${BODY_FILE}`;
const RFC_STEP = {
  name: "RFC history",
  if: gh("!cancelled()"),
  env: {
    EVENT: gh("github.event_name"),
    BASE: gh("github.event.pull_request.base.sha || 'HEAD^1'"),
    HEAD: gh("github.event.pull_request.head.sha || 'HEAD'"),
    BODY: gh("github.event.pull_request.body"),
  },
  run: `if [ "$EVENT" != merge_group ]; then printf '%s\\n' "$BODY" > ${BODY_FILE}; fi
node scripts/check-rfc-history.mjs --base "$BASE" --head "$HEAD" --body-file ${BODY_FILE}
`,
};

const setStep = (ctx, index, key, value) =>
  ctx.doc.setIn([...STEPS, index, key], value);

runWorkflowChecks({
  files: load(),
  clone: (ctx) => ({ doc: ctx.doc.clone() }),
  checks: [
    {
      name: "runs again when the pull request's body is edited",
      check: (ctx) =>
        assert.ok(
          ctx.doc.toJS().on.pull_request.types.includes("edited"),
          "no edited type",
        ),
      mutants: {
        "drops edited": (ctx) =>
          ctx.doc.setIn(
            ["on", "pull_request", "types"],
            ctx.doc
              .toJS()
              .on.pull_request.types.filter((type) => type !== "edited"),
          ),
      },
    },
    {
      name: "the RFC history step reads the base, the head and the body, after a failed step too",
      check: (ctx) => assert.deepEqual(steps(ctx)[rfcIndex(ctx)], RFC_STEP),
      mutants: {
        "drops the if": (ctx) =>
          ctx.doc.deleteIn([...STEPS, rfcIndex(ctx), "if"]),
        "drops the body file": (ctx) =>
          setStep(
            ctx,
            rfcIndex(ctx),
            "run",
            RFC_STEP.run.replace(` --body-file ${BODY_FILE}`, ""),
          ),
        "interpolates the body into the script": (ctx) =>
          setStep(
            ctx,
            rfcIndex(ctx),
            "run",
            RFC_STEP.run.replace('"$BODY"', `'${RFC_STEP.env.BODY}'`),
          ),
        "reads the PR's head as base": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, rfcIndex(ctx), "env", "BASE"],
            RFC_STEP.env.HEAD,
          ),
        "drops the step": (ctx) => ctx.doc.deleteIn([...STEPS, rfcIndex(ctx)]),
      },
    },
    {
      name: "the RFC history step runs after the PR step",
      check: (ctx) => assert.ok(rfcIndex(ctx) > prIndex(ctx)),
      mutants: {
        "moves it first": (ctx) => {
          const item = ctx.doc.getIn([...STEPS, rfcIndex(ctx)]);
          ctx.doc.deleteIn([...STEPS, rfcIndex(ctx)]);
          ctx.doc.getIn(STEPS).items.unshift(item);
        },
      },
    },
    {
      name: "in the merge queue the PR step fetches the pull request's body to the file the check reads",
      check: (ctx) =>
        assert.ok(
          String(steps(ctx)[prIndex(ctx)].run).split("\n").includes(FETCH_BODY),
          "the PR step does not fetch the body",
        ),
      mutants: {
        "drops the fetch": (ctx) =>
          setStep(
            ctx,
            prIndex(ctx),
            "run",
            String(steps(ctx)[prIndex(ctx)].run).replace(`${FETCH_BODY}\n`, ""),
          ),
      },
    },
    {
      name: "the test-change step stays the job's own and comes before the RFC history step",
      check: (ctx) => assert.ok(testChangesIndex(ctx) < rfcIndex(ctx)),
      mutants: {
        "moves the RFC step before the test-change step": (ctx) => {
          const item = ctx.doc.getIn([...STEPS, rfcIndex(ctx)]);
          ctx.doc.deleteIn([...STEPS, rfcIndex(ctx)]);
          ctx.doc.getIn(STEPS).items.splice(testChangesIndex(ctx), 0, item);
        },
      },
    },
  ],
});

// The steps, run as GitHub runs them.

const prStep = step((s) => s.id === "pr", "merge-group PR");
const rfcStep = step(
  (s) => String(s.run).includes("check-rfc-history.mjs"),
  "RFC history",
);
const NUMBER = 7;
const REPOSITORY = "nocentraldb/nocentraldb";
const RFC = "docs/rfc/0009-sdk-api.md";
const DECISION =
  "factory/decisions/2026-11-30-NOC-1-a-page-holds-1000-changes.md";
const decision = (topics) =>
  `# 2026-11-30 · NOC-1 · A page holds 1,000 changes\n\n- Decided by: pm\n- Why: one line\n- Instead of: another\n- Topics: ${topics}\n`;
const REASON = "RFC-change: a typo fix, the sentence says what it said";

/**
 * A pull request (#7) that changes RFC 0009 with `files` besides, and main's
 * newer commit; checked out as the merge queue's commit, the pull request
 * squashed onto main's tip. Its head is refs/pull/7/head of `origin`.
 */
const queue = (t, files = {}) => {
  const { repo, commitWith } = packageRepo(t);
  const base = commitWith("base", { [RFC]: "# RFC 0009\n\nOld.\n" });
  repo.run("checkout", "-q", "-b", "pr");
  const head = commitWith("NOC-1: the RFC", {
    [RFC]: "# RFC 0009\n\nNew.\n",
    ...files,
  });
  repo.run("checkout", "-q", "--detach", base);
  const mainTip = commitWith("main moves on", { "docs/other.md": "o\n" });
  repo.run("merge", "--squash", "-q", "pr");
  repo.run("commit", "-q", "-m", "NOC-1: the RFC (#7)");
  repo.run("update-ref", `refs/pull/${NUMBER}/head`, head);
  repo.run("remote", "add", "origin", repo.dir);
  return { repo, base, head, mainTip };
};

/** A fake `gh` that answers GET pulls/7 with no label and `body`. */
const fakeGh = (t, body) => {
  const bin = mkdtempSync(join(tmpdir(), "changes-gh-"));
  t.after(() => rmSync(bin, { recursive: true, force: true }));
  const pull = join(bin, "pull.json");
  writeFileSync(pull, JSON.stringify({ labels: [], body }));
  writeFileSync(
    join(bin, "gh"),
    `#!/bin/bash
[ "$1 $2 $3" = "api repos/${REPOSITORY}/pulls/${NUMBER} --jq" ] || { echo "unexpected: gh $*" >&2; exit 1; }
jq -r "$4" < '${pull}'
`,
  );
  chmodSync(join(bin, "gh"), 0o755);
  return { PATH: `${bin}:${process.env.PATH}`, GITHUB_REPOSITORY: REPOSITORY };
};

const queueValues = (fixture) => ({
  "${{ github.event_name }}": "merge_group",
  "${{ github.token }}": "a-token",
  "${{ github.event.merge_group.head_ref }}": `refs/heads/gh-readonly-queue/main/pr-${NUMBER}-${fixture.mainTip}`,
  "${{ github.event.pull_request.base.sha || 'HEAD^1' }}": "HEAD^1",
  "${{ github.event.pull_request.head.sha || 'HEAD' }}": "HEAD",
  "${{ github.event.pull_request.body }}": "",
});

/** Runs the PR step, then the RFC history step in its runner directory. */
const runQueue = (t, fixture, body) => {
  const env = fakeGh(t, body);
  const pr = runStep(t, fixture.repo, prStep, queueValues(fixture), env);
  assert.equal(pr.status, 0, pr.stderr);
  return runStep(t, fixture.repo, rfcStep, queueValues(fixture), {
    ...env,
    RUNNER_TEMP: pr.temp,
  });
};

test("in the merge queue an RFC change passes on the body's reason", (t) => {
  const result = runQueue(t, queue(t), `## Summary\n\n${REASON}\n`);
  assert.equal(result.status, 0, result.stderr + result.stdout);
  assert.match(result.stdout, /RFC-change: a typo fix/);
});

test("in the merge queue an RFC change fails with neither a decision nor a reason", (t) => {
  const result = runQueue(t, queue(t), "## Summary\n\nA change.\n");
  assert.equal(result.status, 1, result.stderr + result.stdout);
  assert.match(result.stderr, /RFC 0009 changes with no decision file/);
});

test("in the merge queue an RFC change passes with a decision of its topic and an empty body", (t) => {
  const fixture = queue(t, { [DECISION]: decision("rfc-0009") });
  const result = runQueue(t, fixture, null);
  assert.equal(result.status, 0, result.stderr + result.stdout);
});

const prValues = (fixture, body) => ({
  ...queueValues(fixture),
  "${{ github.event_name }}": "pull_request",
  "${{ github.event.pull_request.base.sha || 'HEAD^1' }}": fixture.mainTip,
  "${{ github.event.pull_request.head.sha || 'HEAD' }}": fixture.head,
  "${{ github.event.pull_request.body }}": body,
});

test("on a pull request the step passes on the event's body, quotes and all", (t) => {
  const fixture = queue(t);
  const body = `It's "fine" $(not run)\n\n${REASON}`;
  const result = runStep(t, fixture.repo, rfcStep, prValues(fixture, body));
  assert.equal(result.status, 0, result.stderr + result.stdout);
  assert.equal(
    readFileSync(join(result.temp, "pr-body.md"), "utf8"),
    `${body}\n`,
  );
});

test("on a pull request the step fails when the body gives no reason", (t) => {
  const fixture = queue(t);
  const result = runStep(t, fixture.repo, rfcStep, prValues(fixture, ""));
  assert.equal(result.status, 1, result.stderr + result.stdout);
});
