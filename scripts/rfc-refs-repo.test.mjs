// The repository's RFC sidecars pass scripts/rfc-refs.mjs (NOC-524), and the
// check rejects mutants of the real files: a copy of docs/rfc/, the decision
// log, GENESIS.md and CONFIG.md with one thing changed each. The first
// sidecar is RFC 0020's, written for the dry run of the design review.
import assert from "node:assert/strict";
import {
  cpSync,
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
import { checkSidecars } from "./rfc-refs.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const SIDECAR = "docs/rfc/0020.refs.md";
const RFC = "docs/rfc/0020-tauri.md";
const COPIED = [
  "docs/rfc",
  "factory/decisions",
  "factory/GENESIS.md",
  "factory/CONFIG.md",
];
const copies = [];
after(() => {
  for (const dir of copies) rmSync(dir, { recursive: true, force: true });
});

/** A copy of what the check reads, with `edit(read, write)` applied to it. */
function mutant(edit) {
  const dir = mkdtempSync(join(tmpdir(), "rfc-refs-repo-"));
  copies.push(dir);
  for (const path of COPIED) {
    mkdirSync(dirname(join(dir, path)), { recursive: true });
    cpSync(join(root, path), join(dir, path), { recursive: true });
  }
  const read = (path) => readFileSync(join(dir, path), "utf8");
  const write = (path, text) => writeFileSync(join(dir, path), text);
  edit(read, write, dir);
  return checkSidecars(dir);
}

/** Replaces the one occurrence of `from` in `path`, which must hold it. */
const replace = (path, from, to) => (read, write) => {
  const text = read(path);
  assert.equal(text.split(from).length, 2, `${path} holds "${from}" once`);
  write(path, text.replace(from, to));
};

const CLOSE_HOLD =
  "2026-11-29-NOC-674-a-tauri-app-keeps-a-reload-s-rich-text-edit-in-the-page-outbox-and-still-holds-a-close-for-at-most-1-s.md";
const SUPERSEDED =
  "2026-11-29-NOC-669-a-tauri-app-holds-a-window-s-close-and-a-quit-for-at-most-1-s-until-the-rich-text-writes-are-answered.md";

test("every sidecar of the repository passes, RFC 0020's among them", () => {
  assert.ok(readFileSync(join(root, SIDECAR), "utf8").length > 0);
  assert.deepEqual(checkSidecars(root), []);
  assert.deepEqual(
    mutant(() => {}),
    [],
    "the copy passes too",
  );
});

const mutants = {
  "the RFC rewords a quoted statement and the sidecar is not updated": [
    replace(RFC, "for at most one second", "for at most two seconds"),
    /0020\.refs\.md:\d+: the quote is not in section "Rich text"/,
  ],
  "the RFC moves a statement to another section": [
    replace(
      RFC,
      "### What the page may not choose",
      "### What the page may not pick",
    ),
    /"## What the page may not choose" is not a heading of docs\/rfc\/0020-tauri\.md/,
  ],
  "the sidecar cites a superseded decision": [
    (read, write) =>
      write(SIDECAR, read(SIDECAR).replaceAll(CLOSE_HOLD, SUPERSEDED)),
    /is superseded by 2026-11-29-NOC-674-a-tauri-app-keeps/,
  ],
  "a cited decision file is gone": [
    (_read, _write, dir) => rmSync(join(dir, "factory/decisions", CLOSE_HOLD)),
    /is not in factory\/decisions\//,
  ],
  "GENESIS no longer holds a quoted sentence": [
    replace(
      "factory/GENESIS.md",
      "The SDK manages keys so developers never handle one.",
      "The SDK manages keys.",
    ),
    /the quote is not in factory\/GENESIS\.md: "The SDK manages keys so/,
  ],
  "a ticket id loses its prefix": [
    replace(
      SIDECAR,
      '"The member is a device: an agent runs the Rust SDK or the MCP server" → decision 2026-12-06-NOC-817-forty-seven-statements-of-rfc-0020-are-decided-as-written.md',
      '"The member is a device: an agent runs the Rust SDK or the MCP server" → ticket 669',
    ),
    /unknown reference "ticket 669"|ticket 669 is not of the form NOC-<number>/,
  ],
};

for (const [name, [edit, message]] of Object.entries(mutants)) {
  test(`rejects the real files when ${name}`, () => {
    const problems = mutant(edit);
    assert.ok(problems.length > 0, "the mutant passed the check");
    assert.ok(
      problems.some((problem) => message.test(problem)),
      problems.join("\n"),
    );
  });
}
