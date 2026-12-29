// space.status.current().filesWaiting and .fileQuota (RFC 0009, "Sync and
// status"; NOC-853, part 1): how many stored files a write set in this
// space that the relay has not committed yet, and whether the relay refused
// the space's last file upload for the quota. Against a fake core; the
// bridge's own tests show what the core sends
// (crates/nocentraldb/src/bridge/tests/stored_files.rs).
import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
const SPACE = "0123456789abcdef0123456789abcdef";

const ALONE = {
  role: "admin",
  initialSyncComplete: false,
  behind: 0,
  gaps: [],
  parked: {},
  newestModel: null,
  rejected: {},
  refused: [],
  lostGrants: [],
  equivocations: [],
  exposed: false,
  waitingForKey: false,
  badPersonKeyRecords: [],
  missingPersonKeys: 0,
  provisionalErasures: [],
  onlyMember: true,
  filesWaiting: 0,
  fileQuota: false,
};

const fake = (status: Record<string, unknown> = ALONE) => {
  let listener: ((event: Uint8Array) => void) | undefined;
  const core: Core = {
    call: async (bytes) => {
      const { id, call } = decode(bytes) as { id: number; call: string };
      switch (call) {
        case "spaces.create":
          return encode({ id, ok: SPACE });
        case "space.status":
          return encode({ id, ok: status });
        default:
          return encode({ id, ok: null });
      }
    },
    terminate: () => {},
    listen: (given) => {
      listener = given;
    },
  };
  const send = (changed: Record<string, unknown>) =>
    listener?.(
      encode({
        event: "spaceStatus",
        space: SPACE,
        status: { ...ALONE, ...changed },
      }),
    );
  return { core, send };
};

test("a new space has no file waiting and no quota refusal", async () => {
  const { core } = fake();
  const db = await connect(core, { model, lock });
  const project = await db.spaces.create();
  expect(project.status.current().filesWaiting).toBe(0);
  expect(project.status.current().fileQuota).toBe(false);
  expectTypeOf(project.status.current().filesWaiting).toEqualTypeOf<number>();
  expectTypeOf(project.status.current().fileQuota).toEqualTypeOf<boolean>();
  await db.close();
});

test("a file waiting and a quota refusal reach subscribers", async () => {
  const { core, send } = fake();
  const db = await connect(core, { model, lock });
  const project = await db.spaces.create();
  const seen: [number, boolean][] = [];
  project.status.subscribe((status) =>
    seen.push([status.filesWaiting, status.fileQuota]),
  );
  send({ filesWaiting: 2, fileQuota: true });
  expect(seen).toEqual([
    [0, false],
    [2, true],
  ]);
  await db.close();
});

test("a status without the values reads as none waiting and no refusal", async () => {
  const { filesWaiting: _, fileQuota: __, ...without } = ALONE;
  const { core } = fake(without);
  const db = await connect(core, { model, lock });
  const project = await db.spaces.create();
  expect(project.status.current().filesWaiting).toBe(0);
  expect(project.status.current().fileQuota).toBe(false);
  await db.close();
});
