// The outbox in the page (RFC 0013, "When the page goes away: the
// outbox"; NOC-655): an entry's key and value, the replay of the entries
// whose lock is free, what it drops and reports, and what it leaves.
// Against a fake localStorage, fake Web Locks and a fake bridge.
import { expect, test } from "vitest";
import { NcError } from "../src/error.ts";
import {
  encodeEntry,
  type OutboxStorage,
  outboxKey,
  parseEntry,
} from "../src/richText/outbox.ts";
import { type Locks, outboxOf } from "../src/richText/replay.ts";

const SPACE = "0123456789abcdef0123456789abcdef";
const NOTE = "fedcba9876543210fedcba9876543210";
const ME = "ab".repeat(32);
const target = { space: SPACE, collection: "notes", id: NOTE, field: "body" };

const storage = (): OutboxStorage & { items: Map<string, string> } => {
  const items = new Map<string, string>();
  return {
    items,
    get length() {
      return items.size;
    },
    key: (index) => [...items.keys()][index] ?? null,
    getItem: (key) => items.get(key) ?? null,
    setItem: (key, value) => {
      items.set(key, value);
    },
    removeItem: (key) => {
      items.delete(key);
    },
  };
};

/** Web Locks where the names in `held` are held by another page. */
const locks = (held = new Set<string>()): Locks & { held: Set<string> } => ({
  held,
  request: async (name, options, callback) => {
    if (held.has(name) && options.ifAvailable) return callback(null);
    return callback({ name });
  },
});

type Answer = Record<string, unknown> | Error;

const outbox = (answer: (args: Record<string, unknown>) => Answer) => {
  const asked: Record<string, unknown>[] = [];
  const dropped: unknown[] = [];
  const store = storage();
  const lock = locks();
  const box = outboxOf({
    ask: async (call, args) => {
      expect(call).toBe("richText.replay");
      asked.push(args);
      const given = answer(args);
      if (given instanceof Error) throw given;
      return given;
    },
    database: "default",
    storage: store,
    locks: lock,
    dropped: (edit) => dropped.push(edit),
  });
  return { box, asked, dropped, store, lock };
};

test("an entry's key names the database, the field and the client id, and its value is version 1", () => {
  expect(outboxKey("default", target, 77)).toBe(
    `nocentraldb/default/rich-text-outbox/${SPACE}/notes/${NOTE}/body/77`,
  );
  const value = encodeEntry(ME, new Uint8Array([1, 2, 250]));
  expect(JSON.parse(value)).toEqual({ v: 1, member: ME, update: "AQL6" });
  expect(parseEntry("default", outboxKey("default", target, 77), value)).toEqual(
    {
      kind: "entry",
      target,
      client: 77,
      member: ME,
      update: new Uint8Array([1, 2, 250]),
    },
  );
  const later = JSON.stringify({ v: 2, member: ME, update: "" });
  expect(parseEntry("default", outboxKey("default", target, 77), later)).toEqual(
    { kind: "later" },
  );
  expect(
    parseEntry("default", outboxKey("default", target, 77), "{not json"),
  ).toEqual({ kind: "unreadable", target });
});

test("the replay writes each entry of its database whose lock is free, and deletes it once written", async () => {
  const { box, asked, store, dropped } = outbox(() => ({ outcome: "written" }));
  const mine = outboxKey("default", target, 77);
  const other = outboxKey("other", target, 78);
  const later = outboxKey("default", target, 79);
  store.setItem(mine, encodeEntry(ME, new Uint8Array([1])));
  store.setItem(other, encodeEntry(ME, new Uint8Array([2])));
  store.setItem(later, JSON.stringify({ v: 2 }));
  await box.replayAll();
  expect(asked).toEqual([
    { ...target, client: 77, update: new Uint8Array([1]), member: ME },
  ]);
  expect([...store.items.keys()].sort()).toEqual([later, other].sort());
  expect(dropped).toEqual([]);
});

test("an entry whose lock another page holds is left to it, and its client id is to avoid", async () => {
  const { box, asked, store, lock } = outbox(() => ({ outcome: "written" }));
  const held = outboxKey("default", target, 77);
  const own = outboxKey("default", target, 80);
  store.setItem(held, encodeEntry(ME, new Uint8Array([1])));
  store.setItem(own, encodeEntry(ME, new Uint8Array([3])));
  lock.held.add(held);
  lock.held.add(own);
  expect(await box.replayField(target, [80])).toEqual([77]);
  expect(asked).toEqual([]);
  expect(store.items.has(held)).toBe(true);
});

test("a taken client id, a refusal and an unreadable entry are dropped and reported, with no content", async () => {
  const answers: Answer[] = [
    { outcome: "clientIdTaken" },
    new NcError("notAllowed", "a reader"),
    { outcome: "unreadable" },
  ];
  const { box, store, dropped } = outbox(() => answers.shift() as Answer);
  for (const client of [1, 2, 3]) {
    store.setItem(
      outboxKey("default", target, client),
      encodeEntry(ME, new Uint8Array([client])),
    );
  }
  store.setItem(outboxKey("default", target, 4), "{not json");
  await box.replayAll();
  expect(store.items.size).toBe(0);
  expect(dropped).toEqual([
    { ...target, reason: "clientIdTaken" },
    { ...target, reason: "refused", code: "notAllowed" },
    { ...target, reason: "unreadable" },
    { ...target, reason: "unreadable" },
  ]);
});

test("an entry the core could not write for its storage stays for the next open", async () => {
  const { box, store, dropped } = outbox(
    () => new NcError("storageFailed", "the disk"),
  );
  const key = outboxKey("default", target, 77);
  store.setItem(key, encodeEntry(ME, new Uint8Array([1])));
  await box.replayAll();
  expect(store.items.has(key)).toBe(true);
  expect(dropped).toEqual([]);
});

test("an entry the browser refuses for quota keeps the one written before", () => {
  const { box, store } = outbox(() => ({ outcome: "written" }));
  const key = outboxKey("default", target, 77);
  expect(box.keep(target, 77, ME, new Uint8Array([1]))).toBe(true);
  store.setItem = () => {
    throw new DOMException("full", "QuotaExceededError");
  };
  expect(box.keep(target, 77, ME, new Uint8Array([1, 2]))).toBe(false);
  expect(store.items.get(key)).toBe(encodeEntry(ME, new Uint8Array([1])));
});

test("an agent's edit replays the field's free entries first and avoids the held ones", async () => {
  const { box, asked, store, lock } = outbox(() => ({ outcome: "written" }));
  store.setItem(
    outboxKey("default", target, 77),
    encodeEntry(ME, new Uint8Array([1])),
  );
  const held = outboxKey("default", target, 78);
  store.setItem(held, encodeEntry(ME, new Uint8Array([2])));
  lock.held.add(held);
  const ops = [
    {
      op: "update",
      collection: "notes",
      id: NOTE,
      values: { body: { $edit: { version: "v", edits: [] } }, title: "T" },
    },
  ];
  await box.beforeEdits(SPACE, ops);
  expect(asked).toHaveLength(1);
  expect(ops[0]?.values.body).toEqual({
    $edit: { version: "v", edits: [], avoid: [78] },
  });
});

test("without localStorage or Web Locks, the outbox does nothing", async () => {
  const box = outboxOf({
    ask: async () => {
      throw new Error("no call");
    },
    database: "default",
    dropped: () => {},
  });
  await box.replayAll();
  expect(await box.replayField(target, [])).toEqual([]);
  expect(box.keep(target, 1, ME, new Uint8Array([1]))).toBe(false);
});
