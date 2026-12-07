// A throwaway database in memory for an app's tests (NOC-810; RFC 0009,
// "Open and close"): `nc.open({ inMemory: true })` asks the core for a
// database in memory, which takes no OPFS, no tab's lock and no record of
// the database, so several are open at once. The browser test
// (scripts/sdk-browser/inMemory.e2e.test.mjs) runs it in each engine.
import { afterEach, expect, test, vi } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import type { Core } from "../src/connect.ts";

const started: Core[] = [];

vi.mock("../src/workerHost.ts", () => ({
  startWorker: () => {
    const calls: { call: string; args: Record<string, unknown> }[] = [];
    const core: Core & { calls: typeof calls } = {
      calls,
      call: async (bytes) => {
        const { id, call, args } = decode(bytes) as {
          id: number;
          call: string;
          args: Record<string, unknown>;
        };
        calls.push({ call, args });
        if (call === "invitation") {
          return encode({ id, ok: { member: "ab".repeat(32) } });
        }
        return encode({ id, ok: null });
      },
      terminate: () => {},
      listen: () => {},
    };
    started.push(core);
    return core;
  },
}));

const tabCore = vi.fn();
vi.mock("../src/tabs.ts", async (original) => ({
  ...(await original<typeof import("../src/tabs.ts")>()),
  tabCore: (...args: unknown[]) => tabCore(...args),
}));

const recorded = vi.fn();
vi.mock("../src/markers.ts", () => ({
  browserMarkers: () => ({
    recorded: async () => {
      recorded();
      return false;
    },
    present: async () => false,
    record: async () => recorded(),
  }),
}));

const { nc } = await import("../src/index.ts");

// A model with no collection, whose lock is never out of date.
const model = nc.model({});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

afterEach(() => {
  started.length = 0;
  vi.unstubAllGlobals();
  tabCore.mockReset();
  recorded.mockReset();
});

/** The calls the core started for the `index`th open received. */
const callsOf = (index: number) =>
  (started[index] as unknown as { calls: { call: string; args: object }[] })
    .calls;

test("inMemory opens the database in memory, with no name", async () => {
  const db = await nc.open({ model, lock, inMemory: true });
  const open = callsOf(0).find((c) => c.call === "open");
  expect(open?.args).toMatchObject({ inMemory: true });
  expect(open?.args).not.toHaveProperty("name");
  await db.close();
});

test("a database in memory takes no tab's lock and leaves no record of itself", async () => {
  vi.stubGlobal("navigator", { locks: {} });
  vi.stubGlobal("BroadcastChannel", class {});
  const db = await nc.open({ model, lock, inMemory: true });
  expect(tabCore).not.toHaveBeenCalled();
  expect(recorded).not.toHaveBeenCalled();
  await db.close();
});

test("two databases in memory are open at once, each in its own core", async () => {
  const one = await nc.open({ model, lock, inMemory: true });
  const two = await nc.open({ model, lock, inMemory: true });
  expect(started).toHaveLength(2);
  await one.close();
  await two.close();
});

test("inMemory with a name is refused with invalidValue, before a core starts", async () => {
  await expect(
    nc.open({ model, lock, inMemory: true, name: "tests" }),
  ).rejects.toMatchObject({ code: "invalidValue" });
  expect(started).toHaveLength(0);
});
