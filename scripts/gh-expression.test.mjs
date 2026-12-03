// The GitHub Actions expression evaluator in scripts/lib/gh-expression.mjs,
// which the workflow contract tests use to run a job's or a step's `if:`
// against an event (NOC-782). It covers the subset of the expression
// language the workflows use, with GitHub's rules: `&&` and `||` return an
// operand, `==` compares strings without regard to case and coerces
// mismatched types to numbers, `.*` maps a property over an array, and a
// missing property is null. Anything outside the subset throws, so a
// workflow that starts to use it fails the contract test instead of being
// read wrongly.
import assert from "node:assert/strict";
import { test } from "node:test";
import { evaluate, truthy } from "./lib/gh-expression.mjs";

const pr = {
  github: {
    event_name: "pull_request",
    event: {
      action: "labeled",
      label: { name: "ci" },
      pull_request: {
        draft: false,
        labels: [{ name: "bug" }, { name: "CI" }],
        stack: { position: 2, size: 3 },
      },
    },
  },
};

test("literals", () => {
  assert.equal(evaluate("'it''s'", {}), "it's");
  assert.equal(evaluate("42", {}), 42);
  assert.equal(evaluate("true", {}), true);
  assert.equal(evaluate("false", {}), false);
  assert.equal(evaluate("null", {}), null);
});

test("the expression wrapper is optional", () => {
  assert.equal(evaluate(`\${{ github.event_name }}`, pr), "pull_request");
  assert.equal(evaluate("github.event_name", pr), "pull_request");
});

test("property access, with a missing property as null", () => {
  assert.equal(evaluate("github.event.pull_request.draft", pr), false);
  assert.equal(evaluate("github.event['label'].name", pr), "ci");
  assert.equal(evaluate("github.event.pull_request.nothing.deeper", pr), null);
  assert.equal(evaluate("github.event.pull_request.stack.size", pr), 3);
});

test(".* maps a property over an array", () => {
  assert.deepEqual(evaluate("github.event.pull_request.labels.*.name", pr), [
    "bug",
    "CI",
  ]);
});

test("== ignores the case of strings and != negates it", () => {
  assert.equal(evaluate("github.event_name == 'PULL_REQUEST'", pr), true);
  assert.equal(evaluate("github.event_name != 'push'", pr), true);
  assert.equal(evaluate("'1' == 1", {}), true);
  assert.equal(evaluate("null == 0", {}), true);
  assert.equal(
    evaluate(
      "github.event.pull_request.stack.position == github.event.pull_request.stack.size",
      pr,
    ),
    false,
  );
});

test("&& and || return an operand, ! negates truthiness", () => {
  assert.equal(evaluate("'' || 'b'", {}), "b");
  assert.equal(evaluate("'a' && 'b'", {}), "b");
  assert.equal(evaluate("0 && 'b'", {}), 0);
  assert.equal(evaluate("!github.event.pull_request.nothing", pr), true);
  assert.equal(evaluate("!(true && false) || false", {}), true);
});

test("&& binds tighter than ||", () => {
  assert.equal(evaluate("true || false && false", {}), true);
  assert.equal(evaluate("(true || false) && false", {}), false);
});

test("contains() on an array and on a string ignores case", () => {
  assert.equal(
    evaluate("contains(github.event.pull_request.labels.*.name, 'ci')", pr),
    true,
  );
  assert.equal(
    evaluate("contains(github.event.pull_request.labels.*.name, 'macos')", pr),
    false,
  );
  assert.equal(evaluate("contains('Hello', 'hell')", {}), true);
});

test("the status functions read the status the caller passes", () => {
  assert.equal(evaluate("always()", {}), true);
  assert.equal(evaluate("success()", {}, { status: "success" }), true);
  assert.equal(evaluate("success()", {}, { status: "failure" }), false);
  assert.equal(evaluate("failure()", {}, { status: "failure" }), true);
  assert.equal(evaluate("cancelled()", {}, { status: "success" }), false);
  assert.equal(evaluate("!cancelled()", {}, { status: "failure" }), true);
});

test("truthy follows GitHub's coercion", () => {
  for (const falsy of [false, 0, "", null, Number.NaN]) {
    assert.equal(truthy(falsy), false, String(falsy));
  }
  for (const value of [true, 1, "false", [], {}]) {
    assert.equal(truthy(value), true, JSON.stringify(value));
  }
});

test("anything outside the subset throws", () => {
  assert.throws(() => evaluate("hashFiles('x')", {}), /hashFiles/);
  assert.throws(() => evaluate("1 < 2", {}), /unexpected/);
  assert.throws(() => evaluate("github.event_name ==", pr), /unexpected/);
  assert.throws(() => evaluate("(true", {}), /unexpected|expected/);
});
