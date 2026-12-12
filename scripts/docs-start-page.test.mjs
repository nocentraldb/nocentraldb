// The docs start page, site/src/content/docs/docs/index.md (NOC-917): it says
// what the current beta, 0.5, does, from the release notes of 0.3.0, 0.4.0
// and 0.5.0, names no older release, and its install lines name the current
// beta, 0.5.0-beta.2, as the landing page's do.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const PAGE = "site/src/content/docs/docs/index.md";
const page = readFileSync(PAGE, "utf8");

/** The body of the level-2 section with this heading, or undefined. */
function section(markdown, heading) {
  const start = markdown.indexOf(`\n## ${heading}\n`);
  if (start < 0) return undefined;
  const body = markdown.slice(start + heading.length + 5);
  const end = body.search(/\n## /);
  return end < 0 ? body : body.slice(0, end);
}

test("the start page is about 0.5 and names no older release", () => {
  const description = page.match(/^description: (.+)$/m)?.[1] ?? "";
  assert.match(description, /0\.5/);
  assert.ok(section(page, "What 0.5 does"), 'no section "What 0.5 does"');
  assert.ok(
    section(page, "What it does not do yet"),
    'no section "What it does not do yet"',
  );
  const old = page.match(/\b0\.[1-4](?:\.\d+)?(?:-beta\.\d+)?\b/g) ?? [];
  assert.deepEqual(old, [], "the page still names an older release");
});

test("the start page's install lines name the current beta, 0.5.0-beta.2", () => {
  for (const line of [
    "npm install @nocentraldb/sdk@beta",
    "cargo add nocentraldb@0.5.0-beta.2",
    "cargo install ncdb --version 0.5.0-beta.2",
  ])
    assert.ok(page.includes(line), `the page does not name ${line}`);
});

test("What 0.5 does names what 0.3, 0.4 and 0.5 added", () => {
  const body = section(page, "What 0.5 does") ?? "";
  // Each from the release notes: pairing through the relay (0.4.0), files in
  // a field (0.5.0), proving an account (0.5.0), databases in memory for
  // browser tests (0.5.0), the causal version (0.5.0), deleting a database
  // (0.4.0), comparing two locks (0.3.0), and the Tauri plugin (0.2.0, which
  // the page did not name yet).
  for (const name of [
    "requestPairing",
    "waitForPairing",
    "nc.file({ inline: true })",
    "db.account.sign",
    "nc.verifyAccountSignature",
    "inMemory: true",
    "space.version",
    "nc.deleteDatabase",
    "ncdb model check --against",
    "tauri-plugin-nocentraldb",
  ])
    assert.ok(body.includes(name), `What 0.5 does does not name ${name}`);
});
