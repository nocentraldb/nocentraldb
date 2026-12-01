// An RFC's History is generated from the decision log (NOC-517, the owner's
// decision of 2026-11-30): `pnpm decisions --rfc NNNN` prints one line per
// decision whose topics name `rfc-NNNN`, in date order, with its date, its
// ticket, its title and the path of its file. A superseded decision stays in
// the History, marked with what superseded it. The RFC itself keeps no
// hand-written History, so two pull requests that change one RFC never edit
// the same line.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { history, readDecisions } from "./decisions.mjs";

const SCRIPT = join(dirname(fileURLToPath(import.meta.url)), "decisions.mjs");
const run = (...args) =>
  spawnSync(process.execPath, [SCRIPT, ...args], { encoding: "utf8" });

const file = (date, ticket, title, topics, supersedes) =>
  [
    `# ${date} · ${ticket} · ${title}`,
    "",
    "- Decided by: pm",
    "- Why: one line",
    "- Instead of: another",
    `- Topics: ${topics}`,
    supersedes ? `- Supersedes: ${supersedes}` : null,
    "",
  ]
    .filter((line) => line !== null)
    .join("\n");

const OLD = "2026-11-10-NOC-3-pages-hold-500-changes.md";
const NEW = "2026-11-12-NOC-7-pages-hold-1000-changes.md";
const FILES = {
  [OLD]: file(
    "2026-11-10",
    "NOC-3",
    "Pages hold 500 changes",
    "relay, rfc-0007",
  ),
  [NEW]: file(
    "2026-11-12",
    "NOC-7",
    "Pages hold 1,000 changes",
    "rfc-0007, relay",
    OLD,
  ),
  "2026-11-11-NOC-5-a-member-id-is-64-hex-digits.md": file(
    "2026-11-11",
    "NOC-5",
    "A member id is 64 hex digits",
    "rfc-0009, ids",
  ),
  "2026-11-11-no-ticket-the-relay-keeps-no-keys.md": file(
    "2026-11-11",
    "no ticket",
    "The relay keeps no keys",
    "rfc-0007",
  ),
  "2026-11-13-NOC-9-the-word-rfc-0007-in-a-title-is-no-topic.md": file(
    "2026-11-13",
    "NOC-9",
    "The word rfc-0007 in a title is no topic",
    "rfc-00070, rfc",
  ),
};

const folder = (t) => {
  const dir = mkdtempSync(join(tmpdir(), "decisions-history-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  for (const [name, text] of Object.entries(FILES))
    writeFileSync(join(dir, name), text);
  return dir;
};

const EXPECTED = [
  `- 2026-11-10 · NOC-3 · Pages hold 500 changes · factory/decisions/${OLD} · superseded by ${NEW}`,
  "- 2026-11-11 · no ticket · The relay keeps no keys · factory/decisions/2026-11-11-no-ticket-the-relay-keeps-no-keys.md",
  `- 2026-11-12 · NOC-7 · Pages hold 1,000 changes · factory/decisions/${NEW}`,
].join("\n");

test("history lists each decision whose topics name the RFC, in date order, superseded ones marked", (t) => {
  const { entries } = readDecisions(folder(t));
  assert.equal(history(entries, "0007"), EXPECTED);
});

test("history of an RFC no decision names is empty", (t) => {
  const { entries } = readDecisions(folder(t));
  assert.equal(history(entries, "0042"), "");
});

test("--rfc prints the History of that RFC", (t) => {
  const result = run("--rfc", "0007", "--dir", folder(t));
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout, `${EXPECTED}\n`);
});

test("--rfc prints nothing for an RFC no decision names", (t) => {
  const result = run("--rfc", "0042", "--dir", folder(t));
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout, "");
});

for (const bad of ["7", "rfc-0007", "00070", "abcd"]) {
  test(`--rfc ${bad} is refused: it takes the RFC's four digits`, (t) => {
    const result = run("--rfc", bad, "--dir", folder(t));
    assert.equal(result.status, 2);
    assert.match(
      result.stderr,
      /--rfc takes an RFC's four digits, such as 0009/,
    );
  });
}

test("--rfc is listed in the usage", () => {
  const result = run("--help");
  assert.match(result.stdout, /--rfc <NNNN> +the History of RFC NNNN/);
});

test("the factory's own decisions give RFC 0009 a History", () => {
  const result = run("--rfc", "0009");
  assert.equal(result.status, 0, result.stderr);
  const lines = result.stdout.trim().split("\n");
  assert.ok(lines.length > 50, `only ${lines.length} lines`);
  for (const line of lines)
    assert.match(
      line,
      /^- \d{4}-\d{2}-\d{2} · .+ · .+ · factory\/decisions\/\S+\.md( · superseded by .+)?$/,
    );
});
