// The roles carry the rule of NOC-517: an RFC's History is generated from the
// decision log, so a coding agent that changes an RFC adds a decision file
// whose topics name it, or gives the reason in its pull request's body, and
// pm reads that reason in review, as it reads a `Test-change:` reason.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (path) => readFileSync(join(root, path), "utf8");

test("the coder role says a PR that changes an RFC adds a decision of its topic or gives the reason", () => {
  const coder = read("factory/roles/coder.md");
  assert.match(coder, /`rfc-NNNN`/);
  assert.match(coder, /`RFC-change: <reason>`/);
  assert.match(coder, /pnpm decisions --rfc NNNN/);
  assert.match(coder, /node scripts\/check-rfc-history\.mjs/);
  assert.match(coder, /no line to "History"/);
});

test("the pm role reads the RFC-change reasons in review", () => {
  const pm = read("factory/roles/pm.md");
  assert.match(pm, /`RFC-change: <reason>`/);
  assert.match(pm, /decides something[^.]*send the PR back/);
});
