// The causal version of objects (RFC 0009, "The causal version of
// objects"; NOC-827): `space.version(ids)` answers a `Version`, the text the
// core gives, and `space.compare(a, b)` answers "before", "after", "equal",
// "concurrent" or "unknown". Both are the core's `space.version` and
// `space.compare` (crates/nocentraldb/src/bridge/causal.rs), which the SDK
// asks with the texts as they are; a refusal arrives as an `nc.Error` with
// the core's code. Against a fake core.
import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { NcError } from "../src/error.ts";
import { nc, type Version } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

const SPACE = "0123456789abcdef0123456789abcdef";
const TASK = "11".repeat(16);
const OTHER = "22".repeat(16);
const OLD = `v1.${"A".repeat(64)}`;
const NEW = `v1.${"B".repeat(64)}`;

/** A core that records each call, answers `space.version` with NEW and `space.compare` with "before", or refuses a version of another space. */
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
      switch (call) {
        case "spaces.get":
          return encode({ id, ok: args.space });
        case "space.version":
          return encode({ id, ok: NEW });
        case "space.compare":
          if (args.b === "v1.another") {
            return encode({
              id,
              error: { code: "invalidValue", message: "another space" },
            });
          }
          return encode({ id, ok: "before" });
        default:
          return encode({ id, ok: null });
      }
    },
    terminate: () => {},
    listen: () => {},
  };
  return { core, calls };
};

const asked = (calls: ReturnType<typeof fake>["calls"], call: string) =>
  calls.filter((c) => c.call === call).map((c) => c.args);

test("version asks the core for the version of the ids and answers its text", async () => {
  const { core, calls } = fake();
  const db = await connect(core, { model, lock });
  const space = await db.spaces.get(SPACE);

  const version = await space.version([TASK, OTHER]);

  expect(version).toBe(NEW);
  expect(asked(calls, "space.version")).toEqual([
    { space: SPACE, ids: [TASK, OTHER] },
  ]);
  expectTypeOf(version).toEqualTypeOf<Version>();
  expectTypeOf<Version>().toEqualTypeOf<string>();
});

test("compare passes both texts as they are and answers the core's answer", async () => {
  const { core, calls } = fake();
  const db = await connect(core, { model, lock });
  const space = await db.spaces.get(SPACE);

  const order = await space.compare(OLD, NEW);

  expect(order).toBe("before");
  expect(asked(calls, "space.compare")).toEqual([
    { space: SPACE, a: OLD, b: NEW },
  ]);
  expectTypeOf(order).toEqualTypeOf<
    "before" | "after" | "equal" | "concurrent" | "unknown"
  >();
});

test("a version the core refuses throws an nc.Error with the core's code", async () => {
  const { core } = fake();
  const db = await connect(core, { model, lock });
  const space = await db.spaces.get(SPACE);

  const refused = await space.compare(OLD, "v1.another").catch((e) => e);

  expect(refused).toBeInstanceOf(NcError);
  expect(refused.code).toBe("invalidValue");
});
