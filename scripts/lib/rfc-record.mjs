// The record of a decided RFC's later changes, as docs/rfc/README.md ("How a
// decided RFC changes") and the owner's decision of 2026-11-10 ask for it
// (factory/decisions/2026-11-10-NOC-100-rfcs-are-rewritten-as-complete-texts-without-amendments.md):
// a change is written into the text, and a decision made after publication
// is kept in short form under "Decisions". "History" is generated from the
// decision log (NOC-517): the RFC's own section holds only the pointer to
// `pnpm decisions --rfc NNNN`, which lists each decision whose topics name
// `rfc-NNNN`, so two pull requests never edit the same History line.
//
// Every RFC's own test calls `assertRecord`.
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { history, readDecisions } from "../decisions.mjs";
import { headings, root, section, slug } from "./rfc-text.mjs";

/**
 * The one RFC that keeps its Decisions section until its follow-up (NOC-709):
 * an open pull request changes it.
 */
export const KEEPS_DECISIONS = "0010";

/** A Decisions entry: a bold dated title that says what changed, then its source. */
export const ENTRY = /^- \*\*(\d{4}-\d{2}-\d{2}) · \S.*\*\*/;

/** The whole text of an RFC's History section: the pointer to the generated History. */
export const historyPointer = (rfc) =>
  `This RFC's History is generated from the [decision log](../../factory/decisions/): \`pnpm decisions --rfc ${rfc}\` lists each decision whose topics name \`rfc-${rfc}\`, with its date and its file.`;

/** Asserts that History holds the pointer to the generated History and nothing else. */
export const assertHistory = (markdown, rfc) => {
  assert.equal(
    section(markdown, "history").trim(),
    historyPointer(rfc),
    "History holds only the pointer to the generated History",
  );
};

/** The lines of RFC `rfc`'s generated History, from the factory's decision log. */
export const generatedHistory = (rfc) =>
  history(readDecisions(join(root, "factory/decisions")).entries, rfc)
    .split("\n")
    .filter(Boolean);

/** The top-level entries of the Decisions section, each with its continuation lines. */
export const decisionEntries = (markdown) => {
  const entries = [];
  for (const line of section(markdown, "decisions").split("\n")) {
    if (line.startsWith("- ")) entries.push(line);
    else if (line.trim() && entries.length)
      entries[entries.length - 1] += `\n${line}`;
  }
  return entries;
};

/**
 * Asserts the Decisions section's place and form. It stands directly before
 * History; each
 * entry is dated and names its source: a decision file of the log, which must
 * exist, or the ticket. An entry names nobody who decided: the decision log
 * records that (Carsten, 2026-11-23, NOC-454 B).
 */
export const assertDecisions = (markdown) => {
  const h2 = headings(markdown)
    .filter((h) => !h.startsWith("#"))
    .filter((h) => markdown.includes(`\n## ${h}\n`))
    .map(slug);
  if (!h2.includes("decisions")) return;
  assert.equal(
    h2[h2.indexOf("decisions") + 1],
    "history",
    "Decisions stands directly before History",
  );
  const entries = decisionEntries(markdown);
  assert.ok(entries.length > 0, "Decisions holds no entry");
  for (const entry of entries) {
    const title = entry.split("\n")[0];
    assert.match(
      title,
      ENTRY,
      `an entry starts "- **YYYY-MM-DD · …**": ${title}`,
    );
    assert.doesNotMatch(
      entry,
      /\b(Carsten|pm)\b/,
      `an entry names who decided it; the decision log records that: ${title}`,
    );
    const files = [
      ...entry.matchAll(/\]\(\.\.\/\.\.\/factory\/decisions\/([^)#\s]+)\)/g),
    ].map((m) => m[1]);
    for (const file of files) {
      assert.ok(
        existsSync(join(root, "factory/decisions", file)),
        `an entry links a decision file that does not exist: ${file}`,
      );
    }
    assert.ok(
      files.length > 0 || /\bNOC-\d+\b/.test(entry),
      `an entry links its decision file or names its ticket: ${title}`,
    );
  }
};

/** Asserts the whole record of RFC `rfc`: History, and Decisions where there is one. */
export const assertRecord = (markdown, rfc) => {
  assertHistory(markdown, rfc);
  assertDecisions(markdown);
};
