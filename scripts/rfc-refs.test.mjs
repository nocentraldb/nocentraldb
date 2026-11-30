// Tests of scripts/rfc-refs.mjs, the check of the RFC sidecars (NOC-524):
// each docs/rfc/NNNN.refs.md lists the statements of RFC NNNN that decide
// something, each under its RFC section with a short quote, and names what
// decided it. The check runs on a small fixture repository. A valid sidecar
// passes; each mutant below breaks exactly one rule and must be rejected
// with its own message, so a rule that cannot fail is caught on every run.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { parse as parseYaml } from "yaml";
import { checkSidecars } from "./rfc-refs.mjs";

const script = join(dirname(fileURLToPath(import.meta.url)), "rfc-refs.mjs");
const roots = [];
after(() => {
  for (const dir of roots) rmSync(dir, { recursive: true, force: true });
});

const CURRENT = "2026-11-02-NOC-7-the-relay-keeps-one-log-per-space.md";
const OLD = "2026-11-01-NOC-3-the-relay-keeps-one-log.md";
const decision = (date, ticket, title, supersedes) =>
  [
    `# ${date} · ${ticket} · ${title}`,
    "",
    "- Decided by: Carsten, 2026-11-02",
    "- Why: a reason.",
    "- Instead of: another option.",
    "- Topics: relay",
    ...(supersedes ? [`- Supersedes: ${supersedes}`] : []),
    "",
  ].join("\n");

const RFC = [
  "# RFC 0042: An example",
  "",
  "**Status.** Decided, 2026-11-02.",
  "",
  "## The log",
  "",
  "The relay keeps one log per space,",
  "and hands it out from a cursor.",
  "",
  "### Limits",
  "",
  "A page holds at most 1,000 changes. A page is never empty.",
  "",
  "```sh",
  "# not a heading: a comment in a code block",
  "```",
  "",
  "## Errors",
  "",
  "A full log is refused with `logFull`. A log is never full for long.",
  "",
].join("\n");

const SIDECAR = [
  "# References of RFC 0042",
  "",
  "Statements of RFC 0042 that decide something, and what decided each.",
  "",
  "## The log",
  "",
  `- "The relay keeps one log per space, and hands it out" → decision ${CURRENT}`,
  "",
  "## Limits",
  "",
  '- "A page holds at most 1,000 changes." → ticket NOC-12; GENESIS "Reads never leave the device."',
  "",
  "## Errors",
  "",
  '- "A full log is refused with `logFull`." → RFC 0009 "fails with `storageFailed`"',
  "",
].join("\n");

/** A fixture repository with the files above, `files` changing or (null) removing some. */
function fixture(files = {}) {
  const root = mkdtempSync(join(tmpdir(), "rfc-refs-"));
  roots.push(root);
  const tree = {
    "factory/CONFIG.md": [
      "| Setting | Value |",
      "| --- | --- |",
      "| Ticket id in commits and PR titles | `NOC-<number>` |",
      "",
    ].join("\n"),
    "factory/GENESIS.md":
      "# GENESIS\n\nEvery member keeps a full copy.\nReads never leave\nthe device.\n",
    [`factory/decisions/${OLD}`]: decision(
      "2026-11-01",
      "NOC-3",
      "The relay keeps one log",
    ),
    [`factory/decisions/${CURRENT}`]: decision(
      "2026-11-02",
      "NOC-7",
      "The relay keeps one log per space",
      OLD,
    ),
    "docs/rfc/0009-sdk-api.md":
      "# RFC 0009\n\n## Errors\n\nA lost key fails with `storageFailed`.\n",
    "docs/rfc/0042-example.md": RFC,
    "docs/rfc/0042.refs.md": SIDECAR,
    ...files,
  };
  for (const [path, content] of Object.entries(tree)) {
    if (content === null) continue;
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), content);
  }
  return root;
}

const sidecarWith = (from, to) => ({
  "docs/rfc/0042.refs.md": SIDECAR.replace(from, to),
});

test("a valid sidecar passes, and a repository without sidecars passes", () => {
  assert.deepEqual(checkSidecars(fixture()), []);
  assert.deepEqual(
    checkSidecars(fixture({ "docs/rfc/0042.refs.md": null })),
    [],
  );
});

test("a quote matches across line breaks and spacing of the RFC", () => {
  assert.deepEqual(
    checkSidecars(
      fixture(
        sidecarWith(
          '"The relay keeps one log per space, and hands it out"',
          '"The relay  keeps one log per space,\tand hands it out"',
        ),
      ),
    ),
    [],
  );
});

/**
 * Each mutant breaks one rule of the valid fixture; the check must report it
 * with the message given, and report nothing else.
 */
const mutants = {
  "a quote no longer in the RFC": [
    sidecarWith("at most 1,000 changes", "at most 2,000 changes"),
    /:11: the quote is not in section "Limits" of docs\/rfc\/0042-example\.md: "A page holds at most 2,000 changes\."/,
  ],
  "a quote that stands in another section of the RFC": [
    sidecarWith("## Errors", "## The log"),
    /:15: the quote is not in section "The log"/,
  ],
  "a quote that names no single statement": [
    sidecarWith('"A page holds at most 1,000 changes."', '"A page"'),
    /:11: the quote appears 2 times in section "Limits"; quote enough to name one statement/,
  ],
  "a section that is no heading of the RFC": [
    sidecarWith("## Limits", "## Bounds"),
    /:9: "## Bounds" is not a heading of docs\/rfc\/0042-example\.md/,
  ],
  "a comment in a code block taken for a heading": [
    sidecarWith("## Limits", "## not a heading: a comment in a code block"),
    /:9: "## not a heading: a comment in a code block" is not a heading/,
  ],
  "a decision file that does not exist": [
    sidecarWith(CURRENT, "2026-11-02-NOC-7-no-such-decision.md"),
    /:7: decision 2026-11-02-NOC-7-no-such-decision\.md is not in factory\/decisions\//,
  ],
  "a decision that a later one supersedes": [
    sidecarWith(CURRENT, OLD),
    new RegExp(
      `:7: decision ${OLD.replaceAll(".", "\\.")} is superseded by ${CURRENT.replaceAll(".", "\\.")}; cite the current decision`,
    ),
  ],
  "a ticket id of another form than CONFIG.md's": [
    sidecarWith("ticket NOC-12", "ticket LIN-12"),
    /:11: ticket LIN-12 is not of the form NOC-<number> \(factory\/CONFIG\.md\)/,
  ],
  "a GENESIS quote that GENESIS does not hold": [
    sidecarWith("Reads never leave the device.", "Reads may leave the device."),
    /:11: the quote is not in factory\/GENESIS\.md: "Reads may leave the device\."/,
  ],
  "an RFC quote that the cited RFC does not hold": [
    sidecarWith("fails with `storageFailed`", "fails with `keyLost`"),
    /:15: the quote is not in docs\/rfc\/0009-sdk-api\.md: "fails with `keyLost`"/,
  ],
  "an RFC that does not exist": [
    sidecarWith('RFC 0009 "', 'RFC 0099 "'),
    /:15: docs\/rfc has no RFC 0099/,
  ],
  "an RFC that cites itself": [
    sidecarWith(
      'RFC 0009 "fails with `storageFailed`"',
      'RFC 0042 "A log is never full for long."',
    ),
    /:15: RFC 0042 cites itself; name what decided the statement/,
  ],
  "a reference of an unknown kind": [
    sidecarWith(`decision ${CURRENT}`, "owner said so"),
    /:7: unknown reference "owner said so"; use decision <file>, ticket <id>, GENESIS "<quote>" or RFC <NNNN> "<quote>"/,
  ],
  "a line with no reference": [
    sidecarWith(` → decision ${CURRENT}`, ""),
    /:7: not a reference line; write - "<quote>" → <reference>; <reference>/,
  ],
  "a reference line before any section": [
    sidecarWith(
      "Statements of RFC 0042",
      `- "The relay keeps one log per space," → decision ${CURRENT}\n\nStatements of RFC 0042`,
    ),
    /:3: a reference line stands before any section heading/,
  ],
  "prose between the reference lines": [
    sidecarWith("## Errors", "Some prose.\n\n## Errors"),
    /:13: not a reference line/,
  ],
  "a first line that names another RFC": [
    sidecarWith("# References of RFC 0042", "# References of RFC 0009"),
    /0042\.refs\.md:1: the first line is not "# References of RFC 0042"/,
  ],
  "a sidecar whose RFC does not exist": [
    { "docs/rfc/0042-example.md": null },
    /0042\.refs\.md: docs\/rfc has no RFC 0042/,
  ],
  "a sidecar named after the RFC's file": [
    {
      "docs/rfc/0042.refs.md": null,
      "docs/rfc/0042-example.refs.md": SIDECAR,
    },
    /0042-example\.refs\.md: a sidecar is named NNNN\.refs\.md/,
  ],
};

for (const [name, [files, message]] of Object.entries(mutants)) {
  test(`rejects ${name}`, () => {
    const problems = checkSidecars(fixture(files));
    assert.equal(problems.length, 1, problems.join("\n"));
    assert.match(problems[0], message);
  });
}

test("--check exits 0 in silence on a valid sidecar, and 1 with every problem", () => {
  const run = (root) =>
    spawnSync(process.execPath, [script, "--check", "--root", root], {
      encoding: "utf8",
    });
  const ok = run(fixture());
  assert.deepEqual([ok.status, ok.stdout, ok.stderr], [0, "", ""]);
  const bad = run(
    fixture(sidecarWith("ticket NOC-12", "ticket LIN-12; ticket noc-1")),
  );
  assert.equal(bad.status, 1);
  assert.match(
    bad.stderr,
    /^rfc-refs: docs\/rfc\/0042\.refs\.md:11: ticket LIN-12/m,
  );
  assert.match(
    bad.stderr,
    /^rfc-refs: docs\/rfc\/0042\.refs\.md:11: ticket noc-1/m,
  );
});

test("an unknown option exits 2 with the usage", () => {
  const result = spawnSync(process.execPath, [script, "--nope"], {
    encoding: "utf8",
  });
  assert.equal(result.status, 2);
  assert.match(result.stderr, /usage: node scripts\/rfc-refs\.mjs --check/);
});

test("pnpm gates runs the check as repo:rfc-refs", () => {
  const moon = parseYaml(
    readFileSync(join(dirname(script), "..", "moon.yml"), "utf8"),
  );
  const task = moon.tasks["rfc-refs"];
  assert.ok(task, "moon.yml has no task `rfc-refs`");
  assert.equal(task.command, "node scripts/rfc-refs.mjs --check");
  for (const input of [
    "/docs/rfc/**/*",
    "/factory/decisions/**/*",
    "/factory/GENESIS.md",
    "/factory/CONFIG.md",
    "/scripts/rfc-refs.mjs",
    "/scripts/decisions.mjs",
  ]) {
    assert.ok(task.inputs.includes(input), `inputs lack ${input}`);
  }
  assert.ok(moon.tasks.gates.deps.includes("~:rfc-refs"), "gates deps");
});
