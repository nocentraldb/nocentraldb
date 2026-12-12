// The docs start page, site/src/content/docs/docs/index.md (NOC-917, the
// owner's direction of 2026-12-12): a reader's first page says briefly what
// NoCentralDB is for, then installs it, sets up a database, writes records
// and queries them, each step runnable (scripts/page-snippets.test.mjs
// type-checks its code). It names no version in its prose and keeps no
// pre-release note and no list of what is not built yet, which has a page of
// its own among the details. Its install lines are rendered from
// release-notes/index.json (site/src/install.mjs), so the page holds them
// in their plain form. It ends by pointing to the details, in the sidebar's
// order.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const PAGE = "site/src/content/docs/docs/index.md";
const page = readFileSync(PAGE, "utf8");
const body = page.slice(page.indexOf("\n---\n", 4) + 5);

/** The prose of a Markdown text: without code blocks and code spans. */
const prose = (markdown) =>
  markdown.replace(/```[^\n]*\n[\s\S]*?```/g, "").replace(/`[^`\n]+`/g, "");

/** The level-2 headings, in order. */
const headings = [...body.matchAll(/^## (.+)$/gm)].map((m) => m[1]);

test("the start page opens with what NoCentralDB is for", () => {
  const first = body.trim().split("\n\n")[0];
  assert.doesNotMatch(first, /^#|^:::/, "the page opens with a paragraph");
  assert.match(first, /local-first database/);
  assert.match(first, /people and agents/);
  assert.match(first, /relay/);
});

test("the start page installs, sets up a database, writes and queries, in that order", () => {
  assert.deepEqual(headings, [
    "Install",
    "Set up a database",
    "Write records",
    "Query them",
    "Go further",
  ]);
});

test("the start page names no version and lists nothing that is not built", () => {
  // Above Go further, whose last link leads to the page of what is not built.
  const text = prose(page.slice(0, page.indexOf("\n## Go further\n")));
  assert.deepEqual(text.match(/\b\d+\.\d+(?:\.\d+)?\b/g) ?? [], []);
  assert.doesNotMatch(text, /pre-release|does not do yet|not built/i);
  assert.doesNotMatch(page, /^:::/m, "no note box");
});

test("the start page installs both SDKs and builds the lock", () => {
  for (const line of [
    "npm install @nocentraldb/sdk",
    "cargo add nocentraldb",
    "npx ncdb model build",
  ])
    assert.ok(page.includes(line), `the page does not run ${line}`);
});

test("the start page's code opens a database, writes records and queries them", () => {
  for (const call of [
    "nc.model(",
    "nc.open(",
    "db.spaces.create()",
    ".write(",
    "db.find(",
    "db.subscribe(",
  ])
    assert.ok(page.includes(call), `the page's code has no ${call}`);
});

test("Go further points to the details in the sidebar's order", () => {
  const further = body.slice(body.indexOf("\n## Go further\n"));
  const links = [...further.matchAll(/\]\((\/docs\/[^)#]*)/g)].map(
    (m) => m[1],
  );
  assert.deepEqual(links, [
    "/docs/how-it-works/",
    "/docs/guides/spaces-and-invitations/",
    "/docs/relay-setup/",
    "/docs/concepts/convergence/",
    "/docs/guides/rust/",
    "/docs/guides/browser/",
    "/docs/guides/tauri/",
    "/docs/not-built-yet/",
  ]);
});
