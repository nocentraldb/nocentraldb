// The details after the docs start page (NOC-917, the owner's direction of
// 2026-12-12), each filling a gap the existing pages left: inviting your
// own devices and agents (docs/spaces-and-invitations.md), setting up a
// relay locally and on AWS (a page of its own), how a change flows through
// the system (the convergence page), and one page for what is not built
// yet, which the start page no longer carries.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { snippets } from "./doc-snippets.mjs";

const DOCS = "site/src/content/docs/docs";
const read = (path) => readFileSync(path, "utf8");

/** The body of the level-2 section with this heading, or undefined. */
function section(markdown, heading) {
  const start = markdown.indexOf(`\n## ${heading}\n`);
  if (start < 0) return undefined;
  const body = markdown.slice(start + heading.length + 5);
  const end = body.search(/\n## /);
  return end < 0 ? body : body.slice(0, end);
}

/** The prose of a Markdown text: without code blocks and code spans. */
const prose = (markdown) =>
  markdown.replace(/```[^\n]*\n[\s\S]*?```/g, "").replace(/`[^`\n]+`/g, "");

test("the spaces guide adds your own devices to the same spaces and an agent to selected ones", () => {
  const guide = read("docs/spaces-and-invitations.md");
  const body = section(guide, "Add your own devices and agents");
  assert.ok(body, 'no section "Add your own devices and agents"');
  const code = snippets(body)
    .map((s) => s.code)
    .join("\n");
  for (const call of [
    'pairing: "request"',
    "db.account.requestPairing(",
    "db.account.pairingRequests()",
    ".accept(",
    "db.account.waitForPairing(",
    "db.account.pairThroughRelay(",
    'kind: "agent"',
    "spaces: [{ space: project.id",
  ])
    assert.ok(code.includes(call), `no snippet shows ${call}`);
  assert.match(body, /every space where a device of the account is an admin/);
  assert.match(body, /An agent joins only the spaces you name/);
});

test("Set up a relay runs one locally and points to the relay on AWS", () => {
  const page = read(`${DOCS}/relay-setup.md`);
  for (const text of [
    "cargo install ncdb-relay-server",
    "ncdb-relay --database relay.sqlite",
    "--allow-invitation",
    "--admission-key",
    'relay: "ws://127.0.0.1:7700"',
    "https://github.com/nocentraldb/nocentraldb/blob/main/docs/relay-deploy.md#use-the-relay-in-your-own-stack",
    "https://github.com/nocentraldb/nocentraldb/blob/main/crates/ncdb-relay-server/README.md",
  ])
    assert.ok(page.includes(text), `the page does not name ${text}`);
  assert.match(page, /construct `Relay`/);
});

test("the convergence page says how a change flows, from the write to the merge", () => {
  const body = section(
    read(`${DOCS}/concepts/convergence.md`),
    "How a change flows",
  );
  assert.ok(body, 'no section "How a change flows"');
  const steps = [...body.matchAll(/^\d+\. \*\*([^*]+)\*\*/gm)].map((m) =>
    m[1].replace(/[.,]$/, ""),
  );
  assert.deepEqual(steps, [
    "The write",
    "The push",
    "The relay",
    "The other members",
    "The merge",
  ]);
});

test("Not built yet holds the list the start page no longer carries, with no version", () => {
  const page = read(`${DOCS}/not-built-yet.md`);
  for (const item of [
    "Node.js and native mobile apps",
    "Stored files",
    "Streams",
    "Work orders",
    "Private windows",
    "A frozen tab in Safari",
  ])
    assert.ok(page.includes(`**${item}.**`), `the page does not list ${item}`);
  assert.deepEqual(prose(page).match(/\b0\.\d+\b/g) ?? [], []);
  assert.match(page, /\/docs\/concepts\/erasure\//);
});

test("the API page names no release, and no docs page keeps a sidebar order", () => {
  const api = read(`${DOCS}/api.md`);
  assert.deepEqual(prose(api).match(/\b0\.\d+\b/g) ?? [], []);
  for (const page of ["spaces", "relay", "convergence", "erasure"])
    assert.doesNotMatch(
      read(`${DOCS}/concepts/${page}.md`),
      /^sidebar:/m,
      `concepts/${page}.md keeps a sidebar order the sidebar no longer reads`,
    );
});

test("the docs carry no RFC page", () => {
  assert.throws(() => read(`${DOCS}/rfcs.md`), /ENOENT/);
});
