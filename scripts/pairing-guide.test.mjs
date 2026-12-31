// The pairing guide, docs/pairing.md (NOC-1036, a part of NOC-1030): its
// TypeScript snippets type-check against the SDK and its Rust snippets
// compile as doctests of `nocentraldb`; it walks the three equal ways in,
// says that the app checks a scanned identity against the signed-in
// account (NOC-1037), names every trap that stays with its error and what
// to do, and names the tests that run its steps, which exist.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { check, snippets } from "./doc-snippets.mjs";
import { root } from "./lib/rfc-text.mjs";

const GUIDE = join(root, "docs", "pairing.md");
const text = () => readFileSync(GUIDE, "utf8");

test("the guide's TypeScript snippets type-check against the SDK", () => {
  const result = check(GUIDE);
  assert.equal(result.ok, true, result.output);
});

test("the guide's Rust snippets compile as doctests of nocentraldb", () => {
  const lib = readFileSync(join(root, "crates/nocentraldb/src/lib.rs"), "utf8");
  assert.match(lib, /include_str!\("\.\.\/\.\.\/\.\.\/docs\/pairing\.md"\)/);
  assert.match(text(), /```rust no_run/);
});

test("the guide's snippets show each way in, on both devices", () => {
  const code = snippets(text())
    .map((s) => s.code)
    .join("\n");
  for (const call of [
    'pairing: "request"',
    "db.account.identity",
    "db.account.requestPairing(",
    "request.challenged",
    "request.completed",
    "db.account.pairingRequests().subscribe(",
    ".challenge()",
    ".accept(",
    "db.account.waitForPairing(",
    "db.invitation()",
    "db.account.pairThroughRelay(",
    "request.withdraw()",
    "db.close()",
    "nc.deleteDatabase(",
  ])
    assert.ok(code.includes(call), `no snippet shows ${call}`);
});

test("the guide walks the three ways in", () => {
  const guide = text();
  for (const heading of [
    "## The new phone scans the paired desktop",
    "## The paired phone scans the new desktop",
    "## Typed words without a camera",
    "## In Rust and in a Tauri app",
  ])
    assert.ok(guide.includes(heading), heading);
});

test("the app checks a scanned identity against the signed-in account (NOC-1037)", () => {
  assert.match(
    text(),
    /check that the identity you read is the account of the person signed in on the phone/,
  );
});

test("the guide names each trap that stays, with its error and what to do", () => {
  const guide = text();
  for (const point of [
    "One database of an origin on OPFS at a time",
    "storageFailed",
    "A database in memory is for tests",
    "cannot be moved to OPFS",
    "stays a member of the account's spaces after it is gone",
    "The new device stays in front",
    "Subscribe once per page",
    "Any object of a request answers it",
    "grey a request out once its `until` has passed",
    "unknownMailbox",
    '`pairingExpired`, reason `"lapsed"`',
    '`pairingExpired`, reason `"replaced"`',
    "`invalidValue`, with `position` 1 or 2 and `triesLeft`",
    "`pairingDeclined`",
    "without `discardUnconfirmed`",
  ])
    assert.ok(guide.includes(point), point);
});

test("the guide names the tests that run its steps, and they exist", () => {
  const guide = text();
  const named = [...guide.matchAll(/`((?:scripts|crates)\/[^`]+)`/g)].map(
    (match) => match[1],
  );
  assert.ok(named.length >= 5, "names the tests");
  for (const file of named) assert.ok(existsSync(join(root, file)), file);
});

test("the spaces guide keeps a short version and links to the pairing guide", () => {
  const spaces = readFileSync(
    join(root, "docs", "spaces-and-invitations.md"),
    "utf8",
  );
  assert.match(spaces, /\[Pair a device\]\(pairing\.md\)/);
});
