// The guide on bringing a second account's data into the first (NOC-788;
// Carsten, 2026-12-04, NOC-721, option 1): the app re-creates the objects,
// and the guide says what that loses, which tickets the flow waits for, and
// how an app avoids the case where it can. Its TypeScript snippets
// type-check against the SDK; scripts/sdk-browser/secondAccount.e2e.test.mjs
// runs its example in a browser against the local relay.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { check, snippets } from "./doc-snippets.mjs";
import { root } from "./lib/rfc-text.mjs";

const GUIDE = join(root, "docs", "second-account.md");
const text = () => readFileSync(GUIDE, "utf8");

test("the guide's TypeScript snippets type-check against the SDK", () => {
  const result = check(GUIDE);
  assert.equal(result.ok, true, result.output);
});

test("the example reads before it pairs, pairs under a new name and writes anew", () => {
  const code = snippets(text())
    .map((s) => s.code)
    .join("\n");
  for (const call of [
    'pairing: "request"',
    "db.account.completePairing(",
    "db.spaces.create()",
    "nc.richText.fromMarkdown(",
    ".after(",
  ])
    assert.ok(code.includes(call), `no snippet shows ${call}`);
});

test("the guide names what the re-created data loses", () => {
  const guide = text();
  for (const lost of ["authorship", "history", "ids"])
    assert.match(guide, new RegExp(`\\b${lost}\\b`), lost);
  assert.match(guide, /references among the re-created objects/i);
});

test("the guide links the tickets the flow waits for: NOC-710 and NOC-531", () => {
  const guide = text();
  assert.match(guide, /NOC-710/);
  assert.match(guide, /linear\.app\/nocentraldb\/issue\/NOC-531/);
  assert.match(guide, /stay on the device/);
});

test("the guide says how an app avoids the case, and that it does not work offline", () => {
  assert.match(text(), /only after the backend admits it/);
  assert.match(text(), /does not work offline/);
});

test("the guide cites the owner's decision", () => {
  assert.match(text(), /factory\/decisions\/2026-12-04-NOC-721-[a-z0-9-]+\.md/);
});

test("the docs index and the spaces guide link it", () => {
  // The site's list of rendered docs, read as text: its module imports the
  // site's own packages, which the repository's tests do not install.
  const index = readFileSync(
    join(root, "site", "src", "repo-docs.mjs"),
    "utf8",
  );
  assert.match(index, /file: "second-account\.md"/);
  const spaces = readFileSync(
    join(root, "docs", "spaces-and-invitations.md"),
    "utf8",
  );
  assert.match(spaces, /\]\(second-account\.md(#[a-z0-9-]+)?\)/);
});
