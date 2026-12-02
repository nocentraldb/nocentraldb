// Tests of NOC-717: the decision log takes decisions that change a contract
// (an RFC, a public API, a format, the factory). The implementation-level
// entries written before carry the topic `impl`, which the default reading
// (`pnpm decisions`, `--index`, `--since`) leaves out and `--all`, `--ticket`,
// `--topic` and `--rfc` include. A session reads the decisions its ticket
// touches by topic and RFC, plus the factory's own, not the whole index.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { readDecisions } from "./decisions.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (path) => readFileSync(join(root, path), "utf8");
const SCRIPT = join(root, "scripts/decisions.mjs");

const run = (...args) =>
  spawnSync(process.execPath, [SCRIPT, ...args], { encoding: "utf8" });

const entry = (date, ticket, title, topics) =>
  [
    `# ${date} · ${ticket} · ${title}`,
    "",
    "- Decided by: coding agent",
    "- Why: one line",
    "- Instead of: the option not taken",
    `- Topics: ${topics}`,
    "",
  ].join("\n");

/** A contract decision, an implementation-level one, and one of an RFC. */
const LOG = {
  "2026-11-08-NOC-22-contract.md": entry(
    "2026-11-08",
    "NOC-22",
    "Contract",
    "factory",
  ),
  "2026-11-09-NOC-30-inner.md": entry(
    "2026-11-09",
    "NOC-30",
    "Inner",
    "relay, impl",
  ),
  "2026-11-10-NOC-31-inner-of-an-rfc.md": entry(
    "2026-11-10",
    "NOC-31",
    "Inner of an RFC",
    "relay, rfc-0007, impl",
  ),
};

const folder = (t) => {
  const dir = mkdtempSync(join(tmpdir(), "decisions-impl-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  for (const [name, text] of Object.entries(LOG))
    writeFileSync(join(dir, name), text);
  return dir;
};

/** The titles --index prints for `args`. */
const indexTitles = (dir, ...args) => {
  const result = run("--index", "--dir", dir, ...args);
  assert.equal(result.status, 0, result.stderr);
  return result.stdout
    .split("\n")
    .filter(Boolean)
    .map((line) => line.split(" · ")[2]);
};

test("--index, --since and the full default leave out impl entries", (t) => {
  const dir = folder(t);
  assert.deepEqual(indexTitles(dir), ["Contract"]);
  assert.deepEqual(indexTitles(dir, "--since", "2026-11-09"), []);
  const full = run("--dir", dir);
  assert.equal(full.status, 0, full.stderr);
  assert.match(full.stdout, /· Contract$/m);
  assert.doesNotMatch(full.stdout, /· Inner/);
});

test("--all includes impl entries", (t) => {
  const dir = folder(t);
  assert.deepEqual(indexTitles(dir, "--all"), [
    "Contract",
    "Inner",
    "Inner of an RFC",
  ]);
});

test("--ticket, --topic and --rfc find impl entries", (t) => {
  const dir = folder(t);
  assert.deepEqual(indexTitles(dir, "--ticket", "NOC-30"), ["Inner"]);
  assert.deepEqual(indexTitles(dir, "--topic", "relay"), [
    "Inner",
    "Inner of an RFC",
  ]);
  assert.deepEqual(indexTitles(dir, "--topic", "impl"), [
    "Inner",
    "Inner of an RFC",
  ]);
  const history = run("--rfc", "0007", "--dir", dir);
  assert.match(history.stdout, /Inner of an RFC/);
});

test("--help says the default leaves out impl and --all includes it", () => {
  const { stdout } = run("--help");
  assert.match(stdout, /impl/);
  assert.match(stdout, /--all .*impl/);
});

/** Topics that mark a contract; an impl entry never carries one. */
const CONTRACT =
  /^(rfc-\d{4}|rfc|factory|public-names|public-api|api|wire|wire-format|on-disk-format|erasure|keys|person-keys|crypto|privacy|gates|merge-rule)$/;

test("the log tags implementation-level entries impl, and none of them touches a contract", () => {
  const { entries } = readDecisions(join(root, "factory/decisions"));
  const impl = entries.filter(({ topics }) => topics.includes("impl"));
  assert.ok(impl.length > 0, "no entry carries impl");
  for (const { file, topics } of impl) {
    assert.deepEqual(
      topics.filter((topic) => CONTRACT.test(topic)),
      [],
      `${file} is impl and touches a contract`,
    );
  }
});

test("the owner's decision of NOC-717 is recorded with a link to the comment", () => {
  const { entries } = readDecisions(join(root, "factory/decisions"));
  const noc717 = entries.filter(({ tickets }) => tickets.includes("NOC-717"));
  assert.equal(noc717.length, 1);
  const [{ text, topics }] = noc717;
  assert.match(text, /^- Decided by: Carsten, 2026-12-01/m);
  assert.match(
    text,
    /https:\/\/linear\.app\/nocentraldb\/issue\/NOC-717\S*#comment-/,
  );
  assert.ok(topics.includes("factory") && topics.includes("log"));
});

test("FACTORY.md says the log takes contract changes and what a session reads at start", () => {
  const text = read("factory/FACTORY.md");
  const section = text.slice(
    text.indexOf("## The decision log"),
    text.indexOf("## How the owner hears back"),
  );
  assert.match(section, /contract/);
  assert.match(section, /`impl`/);
  assert.match(section, /--topic factory/);
  assert.match(section, /--rfc/);
  assert.doesNotMatch(section, /read the log's index before/i);
});

test("the roles and AGENTS.md read by topic, RFC and the factory's decisions, not the whole index", () => {
  for (const path of [
    "factory/roles/coder.md",
    "factory/roles/pm.md",
    "factory/roles/design-reviewer.md",
    "AGENTS.md",
  ]) {
    const text = read(path);
    assert.match(text, /pnpm decisions --topic factory/, path);
    assert.match(text, /--rfc/, path);
    assert.doesNotMatch(
      text,
      /Read the decision log's index with `pnpm decisions --index`|the decision log's index with `pnpm decisions --index`/,
      path,
    );
  }
});
