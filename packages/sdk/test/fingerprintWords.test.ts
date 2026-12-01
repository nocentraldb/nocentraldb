// A fingerprint's words (RFC 0019, "Where it shows"; NOC-729): the
// invitation `db.invitation()` returns carries `fingerprintWords` beside
// `fingerprint`, and `db.account.pairingFingerprintWords(invitation)` gives
// the words of the fingerprint `db.account.pairingFingerprint` gives as
// digits. Both ask the core. Against a fake core that answers, for each of
// the shared vectors' texts, the words docs/rfc/vectors/0019 gives; the
// bridge's own test checks the real core against the same files
// (crates/nocentraldb/src/bridge/tests/fingerprint_words.rs).

import { readFileSync } from "node:fs";
import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { type Invitation, nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

const read = (file: string) =>
  readFileSync(
    new URL(`../../../docs/rfc/vectors/${file}`, import.meta.url),
    "utf8",
  );
/** The lines `name: value` of a vector file, by name. */
const lines = (file: string) =>
  new Map(
    read(file)
      .trim()
      .split("\n")
      .map((line) => line.split(": ") as [string, string]),
  );
const WORDS = lines("0019/fingerprint-words.txt");
const DIGITS = lines("0003/fingerprints.txt");
const NAMES = ["invitation-pairing", "invitation", "invitation-statement"];
/** Each vector's words, by its invitation's text. */
const BY_TEXT = new Map(
  NAMES.map((name) => [
    read(`0003/${name}.txt`).trim(),
    (WORDS.get(name) as string).split(" "),
  ]),
);

const fake = () => {
  const calls: { call: string; args: Record<string, unknown> }[] = [];
  const core: Core = {
    call: async (bytes) => {
      const { id, call, args } = decode(bytes) as {
        id: number;
        call: string;
        args: Record<string, unknown>;
      };
      calls.push({ call, args });
      if (call === "invitation") {
        return encode({
          id,
          ok: {
            text: read("0003/invitation-pairing.txt").trim(),
            fingerprint: DIGITS.get("invitation-pairing"),
            fingerprintWords: BY_TEXT.get(
              read("0003/invitation-pairing.txt").trim(),
            ),
            member: "5b".repeat(32),
          },
        });
      }
      if (call !== "account.pairingFingerprintWords") {
        return encode({ id, ok: null });
      }
      const words = BY_TEXT.get(args.invitation as string);
      return encode(
        words === undefined
          ? {
              id,
              error: { code: "invalidValue", message: "not an invitation" },
            }
          : { id, ok: words },
      );
    },
    terminate: () => {},
    listen: () => {},
  };
  return { core, calls };
};

test("pairingFingerprintWords sends the invitation's text and gives the core's 32 words", async () => {
  const { core, calls } = fake();
  const db = await connect(core, { model, lock });
  for (const name of NAMES) {
    const text = read(`0003/${name}.txt`).trim();
    const words = await db.account.pairingFingerprintWords(
      nc.invitation(text),
    );
    expect(calls.at(-1)).toEqual({
      call: "account.pairingFingerprintWords",
      args: { invitation: text },
    });
    expect(words, name).toEqual((WORDS.get(name) as string).split(" "));
    expect(words).toHaveLength(32);
  }
});

test("pairingFingerprintWords fails with the core's invalidValue for a text the core does not read", async () => {
  const { core } = fake();
  const db = await connect(core, { model, lock });
  await expect(
    db.account.pairingFingerprintWords(nc.invitation("ncdb-invite-1:AAAA")),
  ).rejects.toMatchObject({ code: "invalidValue" });
});

test("the own invitation carries fingerprintWords beside fingerprint", async () => {
  const { core } = fake();
  const db = await connect(core, { model, lock });
  const invitation = await db.invitation();
  expect(invitation.fingerprint).toBe(DIGITS.get("invitation-pairing"));
  expect(invitation.fingerprintWords).toEqual(
    (WORDS.get("invitation-pairing") as string).split(" "),
  );
  expect(nc.invitation(String(invitation)).fingerprintWords).toBeUndefined();
});

test("the fingerprint words' types are 32 texts", async () => {
  const { core } = fake();
  const db = await connect(core, { model, lock });
  expectTypeOf(db.account.pairingFingerprintWords).parameters.toEqualTypeOf<
    [Invitation]
  >();
  expectTypeOf(db.account.pairingFingerprintWords).returns.toEqualTypeOf<
    Promise<readonly string[]>
  >();
  expectTypeOf<Invitation["fingerprintWords"]>().toEqualTypeOf<
    readonly string[] | undefined
  >();
});
