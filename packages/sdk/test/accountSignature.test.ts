// `db.account.sign` and `nc.verifyAccountSignature` (RFC 0009, "Accounts
// and devices"; RFC 0003, "Account signature"; NOC-862). Verification runs
// in TypeScript with the platform's Web Crypto against RFC 0003's vectors,
// which the Rust SDK checks too and whose case `valid` it signs byte for
// byte, so a signature made in one SDK verifies in the other. Signing goes
// to the core, here a fake one.

import { readFileSync } from "node:fs";
import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

const CASES = readFileSync(
  new URL(
    "../../../docs/rfc/vectors/account-signature/cases.txt",
    import.meta.url,
  ),
  "utf8",
);

const hex = (text: string) =>
  Uint8Array.from(text.match(/../g) ?? [], (pair) => Number.parseInt(pair, 16));

/** A context as the file writes it: `<N x a>` is N letters a. */
const context = (text: string) => {
  const many = /^<(\d+) x a>$/.exec(text);
  return many ? "a".repeat(Number(many[1])) : text;
};

const cases = CASES.split("\n\n").map((block) => {
  const field = (name: string) => {
    const line = block.split("\n").find((l) => l.startsWith(`${name} `));
    if (line === undefined) throw new Error(`${name} in ${block}`);
    return line.slice(name.length + 1);
  };
  return {
    name: field("case"),
    identity: field("identity"),
    context: context(field("context")),
    bytes: hex(field("bytes")),
    signature: hex(field("signature")),
    number: field("number") === "none" ? null : Number(field("number")),
  };
});

test("the vectors hold 20 cases", () => {
  expect(cases).toHaveLength(20);
});

test.each(cases)(
  "vector $name answers the number the vectors say",
  async (c) => {
    expect(
      await nc.verifyAccountSignature(
        c.identity,
        c.context,
        c.bytes,
        c.signature,
      ),
    ).toBe(c.number);
  },
);

test("nc.verifyAccountSignature answers a number or null and never throws", async () => {
  const valid = cases[0];
  if (valid === undefined) throw new Error("case valid");
  expectTypeOf(nc.verifyAccountSignature).returns.toEqualTypeOf<
    Promise<number | null>
  >();
  for (const identity of ["", "zz", valid.identity.slice(2)]) {
    expect(
      await nc.verifyAccountSignature(
        identity,
        valid.context,
        valid.bytes,
        valid.signature,
      ),
    ).toBe(null);
  }
  expect(
    await nc.verifyAccountSignature(
      valid.identity,
      valid.context,
      valid.bytes,
      new Uint8Array(),
    ),
  ).toBe(null);
});

const model = nc.model({ tasks: nc.collection({ title: nc.string() }) });
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

test("db.account.sign asks the core for account.sign and answers its bytes", async () => {
  const asked: unknown[] = [];
  const core: Core = {
    call: async (bytes) => {
      const request = decode(bytes) as {
        id: number;
        call: string;
        args: unknown;
      };
      if (request.call === "account.sign") {
        asked.push(request.args);
        return encode({ id: request.id, ok: new Uint8Array([1, 2, 3]) });
      }
      return encode({ id: request.id, ok: null });
    },
    terminate: () => {},
    listen: () => {},
  };
  const db = await connect(core, { model, lock });
  const signature = await db.account.sign(
    "nexflow.it/agent-login",
    new Uint8Array([9]),
  );
  expectTypeOf(signature).toEqualTypeOf<Uint8Array>();
  expect(signature).toEqual(new Uint8Array([1, 2, 3]));
  expect(asked).toEqual([
    { context: "nexflow.it/agent-login", bytes: new Uint8Array([9]) },
  ]);
});
