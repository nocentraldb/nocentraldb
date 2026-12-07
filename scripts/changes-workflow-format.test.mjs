// The `changes` check runs the format check (NOC-835): a pull request that
// changes a file or line scripts/lib/format-files.mjs lists without the label
// `format`, or carries the label and changes none, fails
// (scripts/check-format-files.mjs). The step runs right before the RFC
// history step, after a failed step too, on HEAD^1..HEAD as the other steps
// do. It reads the labels through the API as they stand when it runs, not
// from the event: format-label.yml sets the label with the workflow's token,
// and a label set that way starts no new run. In the merge queue, which
// carries no pull request, the step `pr` reads them.
// scripts/changes-workflow-merge-queue.test.mjs runs the step on a queue's
// commit and on a pull request.
//
// Each check also rejects its mutants (scripts/lib/workflow-checks.mjs).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { parseDocument } from "yaml";
import { root } from "./lib/changes-fixture.mjs";
import { runWorkflowChecks } from "./lib/workflow-checks.mjs";

/** A GitHub Actions expression, `${{ … }}`, as the workflow spells it. */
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
const at = (ctx, pred) => {
  const index = steps(ctx).findIndex(pred);
  assert.notEqual(index, -1, "no step matches");
  return index;
};
const formatStep = (ctx) =>
  at(ctx, (s) => String(s.run).includes("check-format-files.mjs"));
const rfcStep = (ctx) =>
  at(ctx, (s) => String(s.run).includes("check-rfc-history.mjs"));

const FORMAT_ENV = {
  EVENT: gh("github.event_name"),
  GH_TOKEN: gh("github.token"),
  NUMBER: gh("github.event.pull_request.number"),
  QUEUE_LABELS: gh("steps.pr.outputs.labels"),
};
const FORMAT_LABELS =
  'labels=$(gh api "repos/$GITHUB_REPOSITORY/pulls/$NUMBER" --jq \'[.labels[].name] | join(",")\')';
const FORMAT_RUN = `labels="$QUEUE_LABELS"
if [ "$EVENT" != merge_group ]; then
  ${FORMAT_LABELS}
fi
node scripts/check-format-files.mjs --base HEAD^1 --head HEAD --labels "$labels"
`;

runWorkflowChecks({
  files: load(),
  clone: (ctx) => ({ doc: ctx.doc.clone() }),
  checks: [
    {
      name: "runs the format check right before the RFC history check, on HEAD^1..HEAD with the PR's labels, after a failed step too",
      check: (ctx) => {
        const index = formatStep(ctx);
        const step = steps(ctx)[index];
        assert.equal(index, rfcStep(ctx) - 1, "it is not right before");
        assert.deepEqual(step.env, FORMAT_ENV);
        assert.equal(step.run, FORMAT_RUN);
        assert.equal(step.if, gh("!cancelled()"));
        assert.equal(step["continue-on-error"], undefined);
      },
      mutants: {
        "drops --labels": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, formatStep(ctx), "run"],
            FORMAT_RUN.replace(' --labels "$labels"', ""),
          ),
        "reads the labels from the event": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, formatStep(ctx), "run"],
            FORMAT_RUN.replace(
              FORMAT_LABELS,
              `labels="${gh("join(github.event.pull_request.labels.*.name, ',')")}"`,
            ),
          ),
        "never reads the labels in the queue": (ctx) =>
          ctx.doc.deleteIn([...STEPS, formatStep(ctx), "env", "QUEUE_LABELS"]),
        "compares with the event's base": (ctx) =>
          ctx.doc.setIn(
            [...STEPS, formatStep(ctx), "run"],
            FORMAT_RUN.replace(
              "HEAD^1",
              gh("github.event.pull_request.base.sha"),
            ),
          ),
        "may fail without failing the job": (ctx) =>
          ctx.doc.setIn([...STEPS, formatStep(ctx), "continue-on-error"], true),
        "runs only when every step before it passed": (ctx) =>
          ctx.doc.deleteIn([...STEPS, formatStep(ctx), "if"]),
        "runs after the RFC history step": (ctx) => {
          const list = ctx.doc.getIn(STEPS);
          const step = list.items.splice(formatStep(ctx), 1)[0];
          list.items.splice(rfcStep(ctx) + 1, 0, step);
        },
        "is gone": (ctx) => ctx.doc.deleteIn([...STEPS, formatStep(ctx)]),
      },
    },
  ],
});
