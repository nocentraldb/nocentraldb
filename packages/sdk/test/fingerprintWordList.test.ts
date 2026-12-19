// The words that may stand at a position of a fingerprint (RFC 0019, "In
// the SDK": `nc.fingerprintWordList(position)`; pm, 2026-12-13 and
// 2026-12-19, NOC-934 and NOC-935): synchronous, from the TypeScript
// package's own copy of the PGP word list, which must equal the list RFC
// 0019 commits beside its vectors and its SHA-256. The two-syllable words
// stand at odd positions, the three-syllable words at even ones.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { expect, expectTypeOf, test } from "vitest";
import { PGP_WORD_LIST } from "../src/fingerprintWordList.ts";
import { nc } from "../src/index.ts";

const VECTORS = new URL("../../../docs/rfc/vectors/0019/", import.meta.url);
const committed = readFileSync(new URL("pgp-word-list.txt", VECTORS), "utf8");
const sha256 = readFileSync(
  new URL("pgp-word-list.txt.sha256", VECTORS),
  "utf8",
);

test("the package's copy of the word list is byte-identical to the committed list and its SHA-256", () => {
  expect(PGP_WORD_LIST).toBe(committed);
  const digest = createHash("sha256")
    .update(PGP_WORD_LIST, "utf8")
    .digest("hex");
  expect(sha256.trim().split(/\s+/)[0]).toBe(digest);
});

test("odd positions give the two-syllable words and even ones the three-syllable words", () => {
  const lines = committed.split("\n").filter((line) => line !== "");
  expectTypeOf(nc.fingerprintWordList).returns.toEqualTypeOf<
    readonly string[]
  >();
  for (const position of [1, 3, 31]) {
    expect(nc.fingerprintWordList(position)).toEqual(lines.slice(0, 256));
  }
  for (const position of [2, 4, 32]) {
    expect(nc.fingerprintWordList(position)).toEqual(lines.slice(256));
  }
  expect(nc.fingerprintWordList(2)[255]).toBe("Yucatan");
  expect(Object.isFrozen(nc.fingerprintWordList(1))).toBe(true);
});

test("a position outside 1 to 32 throws invalidValue", () => {
  for (const position of [0, 33, 1.5, Number.NaN]) {
    expect(() => nc.fingerprintWordList(position)).toThrow(
      expect.objectContaining({ code: "invalidValue" }),
    );
  }
});
