// nc.open's `files` option (RFC 0009, "Files"; RFC 0022, "On a member";
// NOC-853, part 1): `files: "all"` keeps every stored file local, and the
// SDK passes it to the core as it is; left out, the core loads a file only
// when the app asks for it. Against a fake core; the bridge's own tests
// show that the core takes it (crates/nocentraldb/src/bridge/tests/stored_files.rs).

import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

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
      return encode({ id, ok: null });
    },
    terminate: () => {},
    listen: () => {},
  };
  return { core, calls };
};

test('open passes files: "all" to the core, and nothing when left out', async () => {
  const all = fake();
  const db = await connect(all.core, { model, lock, files: "all" });
  expect(all.calls[0]).toMatchObject({ call: "open", args: { files: "all" } });
  await db.close();
  const left = fake();
  const other = await connect(left.core, { model, lock });
  expect(left.calls[0]?.args.files).toBeUndefined();
  await other.close();
});

test('the option takes "all" alone', () => {
  type Files = NonNullable<Parameters<typeof nc.open>[0]["files"]>;
  expectTypeOf<Files>().toEqualTypeOf<"all">();
});
