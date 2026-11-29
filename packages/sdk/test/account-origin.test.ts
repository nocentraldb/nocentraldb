// `db.account.origin` (RFC 0009, "Accounts and devices"; Carsten,
// 2026-11-29, NOC-586): whether this database created its account, paired
// into it or recovered it, which the core answers on open, or null while
// the database waits to be paired; completing a pairing gives "paired".
// Against a fake core.

import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

const fake = (origin: unknown) => {
  const core: Core = {
    call: async (bytes) => {
      const { id, call } = decode(bytes) as { id: number; call: string };
      switch (call) {
        case "open":
          return encode({ id, ok: { identity: null, origin } });
        case "account.completePairing":
          return encode({
            id,
            ok: { notices: [], identity: null, origin: "paired" },
          });
        default:
          return encode({ id, ok: null });
      }
    },
    terminate: () => {},
    listen: () => {},
  };
  return core;
};

test.each(["created", "paired", "recovered"] as const)(
  "db.account.origin is %s when the core answers it on open",
  async (origin) => {
    const db = await connect(fake(origin), { model, lock });
    expect(db.account.origin).toBe(origin);
  },
);

test("a database waiting to be paired has none until the pairing completes", async () => {
  const db = await connect(fake(null), { model, lock, pairing: "request" });
  expect(db.account.origin).toBeNull();
  await db.account.completePairing(nc.pairingAnswer("ncdb-pair-1:AQ"));
  expect(db.account.origin).toBe("paired");
});

test("an answer the SDK does not know reads as null", async () => {
  const db = await connect(fake("borrowed"), { model, lock });
  expect(db.account.origin).toBeNull();
});

test("its type is the three names or null, and it is read-only", async () => {
  const db = await connect(fake("created"), { model, lock });
  expectTypeOf(db.account.origin).toEqualTypeOf<
    "created" | "paired" | "recovered" | null
  >();
  // At run time the getter refuses the write as well.
  const write = () => {
    // @ts-expect-error: origin is read-only
    db.account.origin = "paired";
  };
  expect(write).toThrow(TypeError);
});
