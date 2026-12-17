// The fingerprint of this database's own account (NOC-994):
// `db.account.fingerprint()` gives its digits and `fingerprintWords()` its
// 32 words, or null while the database waits to be paired, and
// `fingerprintWordsMatch` checks words at their positions against it.
// Against a fake core; the bridge's own test checks the real core
// (crates/nocentraldb/src/bridge/tests/account_fingerprint.rs), and
// scripts/sdk-browser/accountFingerprint.e2e.test.mjs both in the browser.

import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
const DIGITS =
  "12345 67890 12345 67890 12345 67890 12345 67890 12345 67890 12345 67890";
const WORDS = Array.from({ length: 32 }, (_, i) => `word${i + 1}`);

const fake = (fingerprint: boolean) => {
  const calls: { call: string; args: Record<string, unknown> }[] = [];
  const core: Core = {
    call: async (bytes) => {
      const { id, call, args } = decode(bytes) as {
        id: number;
        call: string;
        args: Record<string, unknown>;
      };
      calls.push({ call, args });
      switch (call) {
        case "account.fingerprint":
          return encode({
            id,
            ok: fingerprint
              ? { fingerprint: DIGITS, fingerprintWords: WORDS }
              : null,
          });
        case "account.fingerprintWordsMatch":
          return encode({ id, ok: true });
        default:
          return encode({ id, ok: null });
      }
    },
    terminate: () => {},
    listen: () => {},
  };
  return { core, calls };
};

test("fingerprint and fingerprintWords give the core's digits and words", async () => {
  const { core, calls } = fake(true);
  const db = await connect(core, { model, lock });
  expect(await db.account.fingerprint()).toBe(DIGITS);
  expect(calls.at(-1)).toEqual({ call: "account.fingerprint", args: {} });
  expect(await db.account.fingerprintWords()).toEqual(WORDS);
});

test("a database waiting to be paired has neither", async () => {
  const { core } = fake(false);
  const db = await connect(core, { model, lock, pairing: "request" });
  expect(await db.account.fingerprint()).toBeNull();
  expect(await db.account.fingerprintWords()).toBeNull();
});

test("fingerprintWordsMatch sends the positions and words and gives the core's answer", async () => {
  const { core, calls } = fake(true);
  const db = await connect(core, { model, lock });
  const words = [
    { position: 3, word: "word3" },
    { position: 17, word: "WORD17" },
    { position: 28, word: " word28 " },
  ];
  expect(await db.account.fingerprintWordsMatch(words)).toBe(true);
  expect(calls.at(-1)).toEqual({
    call: "account.fingerprintWordsMatch",
    args: { words },
  });
});

test("the calls' types", async () => {
  const { core } = fake(true);
  const db = await connect(core, { model, lock });
  expectTypeOf(db.account.fingerprint).returns.toEqualTypeOf<
    Promise<string | null>
  >();
  expectTypeOf(db.account.fingerprintWords).returns.toEqualTypeOf<
    Promise<readonly string[] | null>
  >();
  expectTypeOf(db.account.fingerprintWordsMatch).parameters.toEqualTypeOf<
    [readonly { readonly position: number; readonly word: string }[]]
  >();
  expectTypeOf(db.account.fingerprintWordsMatch).returns.toEqualTypeOf<
    Promise<boolean>
  >();
});
