// space.status (RFC 0009, "Sync and status"; NOC-176 slice 4): what a
// space holds that a read does not show. A space handle comes with its
// status, from the core's `space.status`, and the core's `spaceStatus`
// events keep it current (crates/nocentraldb/src/bridge/mod.rs). Against a
// fake core.
import { afterEach, expect, expectTypeOf, test, vi } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
const SPACE = "0123456789abcdef0123456789abcdef";
const OTHER = "fedcba9876543210fedcba9876543210";
const CHANGE = "cc".repeat(32);

const NEW = {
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

const fake = (status: Record<string, unknown> = NEW) => {
  let listener: ((event: Uint8Array) => void) | undefined;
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
        case "spaces.create":
          return encode({ id, ok: SPACE });
        case "spaces.get":
          return encode({ id, ok: args.space });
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
  const send = (space: string, changed: Record<string, unknown>) =>
    listener?.(
      encode({ event: "spaceStatus", space, status: { ...NEW, ...changed } }),
    );
  return { core, calls, send };
};

afterEach(() => {
  vi.useRealTimers();
});

test("a space comes with its status, read with space.status.current()", async () => {
  const { core, calls } = fake();
  const db = await connect(core, { model, lock });
  const project = await db.spaces.create();
  expect(project.status.current()).toEqual({
    role: "admin",
    initialSyncComplete: false,
    behind: 0,
    gaps: [],
    parked: {},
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
  });
  expect(calls.map(({ call }) => call)).toEqual([
    "open",
    "invitation",
    "spaces.create",
    "space.status",
  ]);
  expect(calls[3]?.args).toEqual({ space: SPACE });
});

test("its values keep their details: reasons, refusals, a newer model, provisional erasures", async () => {
  // The clock stands still, so the erasure's age reads as the core sent it.
  vi.useFakeTimers();
  const erasure = {
    change: CHANGE,
    age: 1500,
    canUndo: true,
    performer: "ab".repeat(32),
    notice: { code: "erasurePending", text: "Personal data was erased." },
  };
  const { core } = fake({
    ...NEW,
    role: "removed",
    parked: { anotherModel: 2 },
    newestModel: 3,
    rejected: { badSignature: 1 },
    refused: [{ change: CHANGE, code: "author_not_member" }],
    provisionalErasures: [erasure],
  });
  const db = await connect(core, { model, lock });
  const status = (await db.spaces.get(SPACE)).status.current();
  expect(status.role).toBe("removed");
  expect(status.parked).toEqual({ anotherModel: 2 });
  expect(status.newestModel).toBe(3);
  expect(status.rejected).toEqual({ badSignature: 1 });
  expect(status.refused).toEqual([
    { change: CHANGE, code: "author_not_member" },
  ]);
  expect(status.provisionalErasures).toEqual([erasure]);
});

// NOC-547: a reopen that cannot read a personal field says so.
test("missingPersonKeys counts the person keys the device does not hold", async () => {
  const { core } = fake({ ...NEW, missingPersonKeys: 2 });
  const db = await connect(core, { model, lock });
  const status = (await db.spaces.get(SPACE)).status.current();
  expect(status.missingPersonKeys).toBe(2);
  expectTypeOf(status.missingPersonKeys).toEqualTypeOf<number>();
});

// NOC-742: the core sends a new status when something in it changes, not
// as an erasure's age grows, so current() counts the time since.
test("a provisional erasure's age in current() grows with the time since the status came, without an event", async () => {
  vi.useFakeTimers();
  const erasure = {
    change: CHANGE,
    age: 1500,
    canUndo: true,
    performer: "ab".repeat(32),
    notice: { code: "erasurePending", text: "Personal data was erased." },
  };
  const { core, send } = fake({ ...NEW, provisionalErasures: [erasure] });
  const db = await connect(core, { model, lock });
  const project = await db.spaces.get(SPACE);
  const ages: number[] = [];
  project.status.subscribe((status) =>
    ages.push(status.provisionalErasures[0]?.age ?? -1),
  );
  expect(ages).toEqual([1500]);

  vi.advanceTimersByTime(2000);

  expect(project.status.current().provisionalErasures[0]?.age).toBe(3500);
  expect(ages).toEqual([1500]);
  send(SPACE, { provisionalErasures: [{ ...erasure, age: 4000 }] });
  expect(ages).toEqual([1500, 4000]);
  vi.advanceTimersByTime(500);
  expect(project.status.current().provisionalErasures[0]?.age).toBe(4500);
  await db.close();
});

test("a spaceStatus event changes current() and calls subscribers of that space only", async () => {
  const { core, send } = fake();
  const db = await connect(core, { model, lock });
  const project = await db.spaces.create();
  const again = await db.spaces.get(SPACE);
  const seen: boolean[] = [];
  const stop = project.status.subscribe((status) =>
    seen.push(status.initialSyncComplete),
  );
  expect(seen).toEqual([false]);
  send(OTHER, { initialSyncComplete: true });
  expect(seen).toEqual([false]);
  send(SPACE, { initialSyncComplete: true, behind: 4 });
  expect(seen).toEqual([false, true]);
  expect(project.status.current().behind).toBe(4);
  expect(again.status.current().behind).toBe(4);
  stop();
  send(SPACE, { behind: 0 });
  expect(seen).toEqual([false, true]);
  await db.close();
});

test("closing the database stops every status subscription", async () => {
  const { core, send } = fake();
  const db = await connect(core, { model, lock });
  const project = await db.spaces.create();
  const seen: number[] = [];
  project.status.subscribe((status) => seen.push(status.behind));
  await db.close();
  send(SPACE, { behind: 9 });
  expect(seen).toEqual([0]);
});

test("its types are RFC 0009's", async () => {
  const { core } = fake();
  const db = await connect(core, { model, lock });
  const status = (await db.spaces.create()).status.current();
  expectTypeOf(status.role).toEqualTypeOf<
    "reader" | "writer" | "admin" | "removed"
  >();
  expectTypeOf(status.behind).toEqualTypeOf<number>();
  expectTypeOf(status.gaps).toEqualTypeOf<readonly string[]>();
  expectTypeOf(status.parked).toEqualTypeOf<Readonly<Record<string, number>>>();
  expectTypeOf(status.newestModel).toEqualTypeOf<number | undefined>();
  expectTypeOf(status.refused).toEqualTypeOf<
    readonly { readonly change: string; readonly code: string }[]
  >();
  expectTypeOf(status.provisionalErasures[0]?.age).toEqualTypeOf<
    number | undefined
  >();
});

// NOC-1063: a takeover asks the new core for each space's status again; a
// listener that reads the database on each call would otherwise take a
// hidden tab's database over again and again.
test("a takeover that finds the same status, an erasure older, does not call the listener again; a new one does (NOC-1063)", async () => {
  const erasure = {
    change: CHANGE,
    age: 1500,
    canUndo: true,
    performer: "ab".repeat(32),
    notice: { code: "erasurePending", text: "Personal data was erased." },
  };
  let status: Record<string, unknown> = {
    ...NEW,
    provisionalErasures: [erasure],
  };
  const { core } = fake();
  const call = core.call;
  let listener: ((event: Uint8Array) => void) | undefined;
  const listen = core.listen;
  core.listen = (given) => {
    listener = given;
    listen(given);
  };
  core.call = async (bytes) => {
    const { id, call: name } = decode(bytes) as { id: number; call: string };
    if (name === "space.status") return encode({ id, ok: status });
    return call(bytes);
  };
  const db = await connect(core, { model, lock });
  const project = await db.spaces.create();
  const seen: { behind: number }[] = [];
  project.status.subscribe((given) => seen.push(given));
  status = { ...status, provisionalErasures: [{ ...erasure, age: 2500 }] };
  listener?.(encode({ event: "reopened", sync: { connection: "none" } }));
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(seen).toHaveLength(1);
  status = { ...status, behind: 3 };
  listener?.(encode({ event: "reopened", sync: { connection: "none" } }));
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(seen.map((given) => given.behind)).toEqual([0, 3]);
});
