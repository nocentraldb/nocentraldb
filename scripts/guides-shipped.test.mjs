// The guides show what 0.3 to 0.5 ship (NOC-918), in the order the
// consumers need it: account signatures and the pairing fingerprint's words
// first, as nexflow.it and nexus-flow use them, then a sub-agent's parent,
// the causal version of objects, the rich-text edits and statuses, files in
// a field and deleting a database. Each item has a section in the guide it
// belongs in, whose snippets the guide's own type check or doctests cover,
// and which names the test that runs its calls.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { check } from "./doc-snippets.mjs";
import { root } from "./lib/rfc-text.mjs";

const guide = (file) => readFileSync(join(root, "docs", file), "utf8");

/** The section of `markdown` under the heading `heading`, up to the next heading of its level or above. */
const section = (markdown, heading) => {
  const lines = markdown.split("\n");
  const start = lines.findIndex((line) =>
    /^#{2,4} /.test(line) ? line.replace(/^#+ /, "") === heading : false,
  );
  assert.ok(start >= 0, `no section "${heading}"`);
  const level = lines[start].match(/^#+/)[0].length;
  let fenced = false;
  const body = [];
  for (const line of lines.slice(start + 1)) {
    if (line.startsWith("```")) fenced = !fenced;
    const next = !fenced && line.match(/^(#+) /);
    if (next && next[1].length <= level) break;
    body.push(line);
  }
  return body.join("\n");
};

/** Asserts that `text` shows each of `calls` and names each test in `tests`, which exists. */
const shows = (text, calls, tests) => {
  for (const call of calls) assert.ok(text.includes(call), `shows ${call}`);
  for (const file of tests) {
    assert.ok(text.includes(file), `names the test ${file}`);
    assert.ok(existsSync(join(root, file)), `${file} exists`);
  }
};

test("1. the spaces guide proves to a backend that an app acts for the account", () => {
  const text = section(
    guide("spaces-and-invitations.md"),
    "Prove to your backend that the app acts for the account",
  );
  shows(
    text,
    [
      "db.account.sign(",
      "verify_account_signature(",
      "nc.verifyAccountSignature",
    ],
    [
      "packages/sdk/test/accountSignature.test.ts",
      "crates/nocentraldb/tests/account_signature.rs",
    ],
  );
  assert.match(text, /carries no time/, "a fresh challenge against a replay");
  assert.match(text, /`notAllowed`/, "who cannot sign");
  assert.match(text, /highest number/, "a replaced account key");
});

test("2. the browser guide compares the pairing fingerprint as 32 words", () => {
  const text = section(
    guide("getting-started-browser.md"),
    "15. Pair a second device of your own account",
  );
  shows(
    text,
    ["fingerprintWords", "db.account.pairingFingerprintWords("],
    ["packages/sdk/test/fingerprintWords.test.ts"],
  );
  assert.match(text, /eight blocks of four/);
});

test("3. the spaces guide shows a sub-agent under the agent that started it", () => {
  const text = section(
    guide("spaces-and-invitations.md"),
    "Show an agent's sub-agents",
  );
  shows(
    text,
    ["members.list()", ".parent"],
    ["packages/sdk/test/members.test.ts"],
  );
});

test("4. the browser guide keeps the causal version of a derived result", () => {
  const text = section(
    guide("getting-started-browser.md"),
    "17. Tell whether a derived result is still current",
  );
  shows(
    text,
    [".version([", ".compare(", '"unknown"', '"before"', '"concurrent"'],
    ["packages/sdk/test/causal.test.ts"],
  );
  assert.match(text, /not the objects they link/);
});

test("5. a rendered rich-text guide shows an agent's anchored edits, a mention mid-sentence and a declared empty block node", () => {
  // site/src/repo-docs.mjs lists the docs the site renders; the site is a
  // pnpm project of its own, so its module is read as text here.
  const rendered = readFileSync(join(root, "site/src/repo-docs.mjs"), "utf8");
  assert.match(rendered, /file: "rich-text\.md"/, "the site renders it");
  const markdown = guide("rich-text.md");
  const result = check(join(root, "docs", "rich-text.md"));
  assert.equal(result.ok, true, result.output);
  shows(
    section(markdown, "An agent edits by quoting"),
    ["readRichText(", "nc.richText.edit(", "[@](ncdb:", "editNotSupported"],
    ["crates/ncdb-core/tests/rich_text_anchor/split.rs"],
  );
  shows(
    section(markdown, "A node without content"),
    ["nc.richText.fromMarkdown(", "<ownerRules></ownerRules>"],
    [
      "crates/ncdb-core/tests/rich_text_from_markdown_nodes.rs",
      "crates/ncdb-core/tests/rich_text_anchor/nodes.rs",
    ],
  );
});

test("6. the rich-text guide tells an editor's unsaved edits from a read-only one and its reason", () => {
  const text = section(
    guide("rich-text.md"),
    "Tell the person what the editor can do",
  );
  shows(
    text,
    ["onStatus(", '"notSaved"', '"readOnly"', "status.reason", "retry()"],
    [
      "packages/sdk/test/richTextNotSaved.test.ts",
      "packages/sdk/test/richTextRefusedReason.test.ts",
    ],
  );
});

test("7. the browser guide keeps a small file in a field", () => {
  const text = section(
    guide("getting-started-browser.md"),
    "A small file in a field",
  );
  shows(
    text,
    ["nc.file({ inline: true })", "fileTooLarge", "InlineFile"],
    [
      "packages/sdk/test/inlineFile.test.ts",
      "crates/nocentraldb/tests/write_inline_files.rs",
    ],
  );
  assert.match(text, /256 KiB/);
});

test("8. the browser and Rust guides delete a closed database with its keys", () => {
  shows(
    section(guide("getting-started-browser.md"), "Delete a database"),
    ["nc.deleteDatabase(", "discardUnconfirmed"],
    ["scripts/sdk-browser/deleteDatabase.e2e.test.mjs"],
  );
  shows(
    section(guide("getting-started.md"), "Delete a database"),
    ["nocentraldb::delete_database(", "delete_database_with"],
    ["crates/nocentraldb/src/delete_tests.rs"],
  );
});
