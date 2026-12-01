// The record of an RFC's later changes (scripts/lib/rfc-record.mjs, NOC-362,
// NOC-517): History is generated from the decision log, so the RFC's own
// History section holds only the pointer to `pnpm decisions --rfc NNNN`; a
// Decisions section stands directly before History, and each entry is dated,
// says what changed and links its decision file, or names its ticket where
// the decision has no entry in the log. An entry names nobody who decided:
// the decision log records that (Carsten, 2026-11-23, NOC-454 B). These
// tests feed the helper small RFCs, so a helper that lets a wrong record
// through fails here.
import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import {
  assertRecord,
  decisionEntries,
  generatedHistory,
  historyPointer,
} from "./lib/rfc-record.mjs";
import { read, root } from "./lib/rfc-text.mjs";

const FILE =
  "2026-11-10-NOC-100-rfcs-are-rewritten-as-complete-texts-without-amendments.md";

const rfc = ({ decisions, history = [historyPointer("9999")] }) =>
  [
    "# RFC 9999: A test",
    "",
    "## The design",
    "",
    "Text.",
    "",
    ...(decisions === undefined ? [] : ["## Decisions", "", ...decisions, ""]),
    "## History",
    "",
    ...history,
    "",
    "## How this RFC is tested",
    "",
    "Tests.",
    "",
  ].join("\n");

test("the pointer names the RFC's own topic and the reading command", () => {
  assert.equal(
    historyPointer("0009"),
    "This RFC's History is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc 0009` lists each decision whose topics name `rfc-0009`, with its date and its file.",
  );
});

test("a History that holds the pointer alone holds", () => {
  assertRecord(rfc({}), "9999");
});

test("a History that holds the pointer and a Decisions entry hold", () => {
  assertRecord(
    rfc({
      decisions: [
        `- **2026-11-12 · Personal values are sealed under a subkey.** ([decision](../../factory/decisions/${FILE}))`,
        "- **2026-11-13 · A ticket's decision.** (NOC-298)",
      ],
    }),
    "9999",
  );
});

test("a hand-written History line is refused, before or after the pointer", () => {
  const line = "- 2026-11-12 · Something (NOC-1, #2)";
  for (const history of [
    [line],
    [historyPointer("9999"), "", line],
    [line, "", historyPointer("9999")],
  ]) {
    assert.throws(
      () => assertRecord(rfc({ history }), "9999"),
      /History holds only the pointer/,
    );
  }
});

test("a pointer to another RFC's History is refused", () => {
  assert.throws(
    () => assertRecord(rfc({ history: [historyPointer("0009")] }), "9999"),
    /History holds only the pointer/,
  );
});

test("Decisions stands directly before History", () => {
  const text = rfc({
    decisions: ["- **2026-11-12 · A decision.** (NOC-1)"],
  }).replace("## History", "## Something between\n\nText.\n\n## History");
  assert.throws(() => assertRecord(text, "9999"));
});

test("an entry is dated and names its source, and names nobody who decided", () => {
  for (const entry of [
    "- A decision without a date (NOC-1).",
    "- **2026-11-12 · A decision.** No source.",
    "- **2026-11-12 · A decision.** ([decision](../../factory/decisions/2026-11-12-NOC-1-no-such-file.md))",
    "- **2026-11-12 · A decision.** (Carsten, 2026-11-12, NOC-1)",
    "- **2026-11-12 · A decision.** (pm, 2026-11-12, NOC-1)",
    `- **2026-11-12 · A decision.** (pm, 2026-11-22, NOC-379, recording the coding agent's call on NOC-57 as shipped in #215; [decision](../../factory/decisions/${FILE}))`,
  ]) {
    assert.throws(
      () => assertRecord(rfc({ decisions: [entry] }), "9999"),
      undefined,
      entry,
    );
  }
});

// Every RFC's own record holds, RFC 0012 included, which has no test file of
// its own that checks it, and every RFC's generated History is not empty.
for (const file of readdirSync(join(root, "docs/rfc")).filter((f) =>
  /^\d{4}-.*\.md$/.test(f),
)) {
  const number = file.slice(0, 4);
  test(`docs/rfc/${file} keeps its record in the form`, () => {
    assertRecord(read(`docs/rfc/${file}`), number);
  });
  test(`RFC ${number}'s generated History names at least one decision`, () => {
    assert.ok(generatedHistory(number).length > 0);
  });
}

// Every decision an RFC's Decisions section links names the RFC in its
// topics, so it stands in the RFC's generated History.
for (const file of readdirSync(join(root, "docs/rfc")).filter((f) =>
  /^\d{4}-.*\.md$/.test(f),
)) {
  const number = file.slice(0, 4);
  test(`each decision RFC ${number}'s Decisions link stands in its generated History`, () => {
    const listed = generatedHistory(number).join("\n");
    const text = read(`docs/rfc/${file}`);
    const decisions = text.includes("\n## Decisions\n")
      ? decisionEntries(text).join("\n")
      : "";
    const linked = [
      ...decisions.matchAll(
        /\]\(\.\.\/\.\.\/factory\/decisions\/([^)#\s]+)\)/g,
      ),
    ].map((m) => m[1]);
    for (const decision of linked)
      assert.ok(
        listed.includes(`factory/decisions/${decision}`),
        `${decision} does not name rfc-${number} in its topics`,
      );
  });
}
