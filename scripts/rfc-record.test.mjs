// The record of an RFC's later changes (scripts/lib/rfc-record.mjs, NOC-362,
// NOC-517, NOC-709): History is generated from the decision log, so the
// RFC's own History section holds only the pointer to `pnpm decisions --rfc
// NNNN`, and an RFC keeps no Decisions section: the generated list holds its
// decisions (Carsten, 2026-12-01, NOC-709, option 1). RFC 0010 keeps its
// section until its follow-up, in the form it had: each entry dated, linking
// its decision file or naming its ticket, and naming nobody who decided
// (Carsten, 2026-11-23, NOC-454 B). These tests feed the helper small RFCs,
// so a helper that lets a wrong record through fails here.
import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import {
  assertRecord,
  generatedHistory,
  historyPointer,
  KEEPS_DECISIONS,
} from "./lib/rfc-record.mjs";
import { read, root, section } from "./lib/rfc-text.mjs";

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

test("a Decisions section is refused: the generated list holds the decisions", () => {
  assert.throws(
    () =>
      assertRecord(
        rfc({
          decisions: [
            `- **2026-11-12 · Personal values are sealed under a subkey.** ([decision](../../factory/decisions/${FILE}))`,
          ],
        }),
        "9999",
      ),
    /keeps no Decisions section/,
  );
});

test("RFC 0010 alone keeps its Decisions section until its follow-up", () => {
  assert.equal(KEEPS_DECISIONS, "0010");
  assertRecord(
    rfc({
      decisions: [
        `- **2026-11-12 · Personal values are sealed under a subkey.** ([decision](../../factory/decisions/${FILE}))`,
        "- **2026-11-13 · A ticket's decision.** (NOC-298)",
      ],
      history: [historyPointer("0010")],
    }),
    "0010",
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

test("RFC 0010's Decisions stands directly before History", () => {
  const text = rfc({
    decisions: ["- **2026-11-12 · A decision.** (NOC-1)"],
    history: [historyPointer("0010")],
  }).replace("## History", "## Something between\n\nText.\n\n## History");
  assert.throws(() => assertRecord(text, "0010"), /directly before History/);
});

test("an entry of RFC 0010's Decisions is dated and names its source, and names nobody who decided", () => {
  for (const entry of [
    "- A decision without a date (NOC-1).",
    "- **2026-11-12 · A decision.** No source.",
    "- **2026-11-12 · A decision.** ([decision](../../factory/decisions/2026-11-12-NOC-1-no-such-file.md))",
    "- **2026-11-12 · A decision.** (Carsten, 2026-11-12, NOC-1)",
    "- **2026-11-12 · A decision.** (pm, 2026-11-12, NOC-1)",
    `- **2026-11-12 · A decision.** (pm, 2026-11-22, NOC-379, recording the coding agent's call on NOC-57 as shipped in #215; [decision](../../factory/decisions/${FILE}))`,
  ]) {
    assert.throws(
      () =>
        assertRecord(
          rfc({ decisions: [entry], history: [historyPointer("0010")] }),
          "0010",
        ),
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

// Every decision RFC 0010's Decisions section links names the RFC in its
// topics, so it stands in the RFC's generated History.
for (const file of readdirSync(join(root, "docs/rfc")).filter((f) =>
  f.startsWith(`${KEEPS_DECISIONS}-`),
)) {
  const number = file.slice(0, 4);
  test(`each decision RFC ${number}'s Decisions link stands in its generated History`, () => {
    const listed = generatedHistory(number).join("\n");
    const decisions = section(read(`docs/rfc/${file}`), "decisions");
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
