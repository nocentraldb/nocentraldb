// A state the core reports after `open` answered but before `connect`
// listens, while it asks for the invitation, reaches the page (NOC-783).
// The worker and the tabs layer drop a state event that comes before a
// listener (heldEvents.ts), since `open`'s answer carries a newer state:
// one that comes after that answer is newer than it, and the page keeps
// it. Against a fake core that holds events as the worker does.
import { expect, test, vi } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { heldEvents } from "../src/heldEvents.ts";
import { nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

const status = (connection: string) => ({
  connection,
  unconfirmed: 0,
  refused: 0,
  epochChanged: false,
  error: null,
});
const durability = (unconfirmed: number) => ({
  storage: "persistent",
  unconfirmed,
  oldestUnconfirmedAt: null,
  atRisk: false,
});

/** A core whose `open` answers an offline, empty copy, and which sends `before` before that answer and `window` while it answers `invitation`. */
const fake = (
  window: Record<string, unknown>[],
  before: Record<string, unknown>[] = [],
) => {
  const events = heldEvents();
  const core: Core = {
    call: async (bytes) => {
      const { id, call } = decode(bytes) as { id: number; call: string };
      if (call === "open") {
        for (const event of before) events.emit(encode(event));
        return encode({
          id,
          ok: { sync: status("offline"), durability: durability(0) },
        });
      }
      if (call === "invitation") {
        for (const event of window) events.emit(encode(event));
        return encode({ id, ok: { member: "ab".repeat(32) } });
      }
      return encode({ id, ok: null });
    },
    terminate: () => {},
    listen: events.listen,
  };
  return core;
};

test("a sync status the core sends between open and listen is the page's current one", async () => {
  const core = fake([{ event: "sync", status: status("connected") }]);
  const db = await connect(core, { model, lock });
  expect(db.sync.current().connection).toBe("connected");
});

test("a durability the core sends between open and listen is the page's current one", async () => {
  vi.stubGlobal("navigator", {});
  const core = fake([{ event: "durability", durability: durability(2) }]);
  const db = await connect(core, { model, lock });
  expect(db.durability.current().unconfirmed).toBe(2);
  vi.unstubAllGlobals();
});

test("a state the core sends before open answers stays older than the answer", async () => {
  const core = fake([], [{ event: "sync", status: status("connecting") }]);
  const db = await connect(core, { model, lock });
  expect(db.sync.current().connection).toBe("offline");
});

test("folds the core sends between open and listen open the database", async () => {
  const core = fake([
    {
      event: "folded",
      folds: [{ space: "aa".repeat(32), collections: ["tasks"], changes: [] }],
    },
  ]);
  const db = await connect(core, { model, lock });
  expect(db.sync.current().connection).toBe("offline");
});
