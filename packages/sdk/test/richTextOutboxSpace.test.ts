// The outbox in the page through `nc.open` and `space.richText` (RFC 0013,
// "When the page goes away: the outbox"; NOC-655): the open replays the
// entries before it resolves, a hidden page puts the binding's unanswered
// edit into its entry synchronously, the answer deletes it, a binding
// opens avoiding the client ids of entries another page holds, and what is
// dropped shows in `db.durability`. Against a fake core, a fake
// localStorage and fake Web Locks.
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import * as Y from "yjs";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";
import { encodeEntry, outboxKey } from "../src/richText/outbox.ts";

const model = nc.model({
  notes: nc.collection({ title: nc.string(), body: nc.richText() }),
});
const lock = {
  model: { id: "00112233445566778899aabbccddeeff" },
  collections: {
    notes: { fields: { body: { type: "ncdb/richText", rule: 1, since: 1 } } },
  },
};
const SPACE = "0123456789abcdef0123456789abcdef";
const NOTE = "fedcba9876543210fedcba9876543210";
const ME = "ab".repeat(32);
const target = { space: SPACE, collection: "notes", id: NOTE, field: "body" };

let items: Map<string, string>;
let held: Set<string>;
beforeEach(() => {
  items = new Map();
  held = new Set();
  vi.stubGlobal("localStorage", {
    get length() {
      return items.size;
    },
    key: (index: number) => [...items.keys()][index] ?? null,
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => items.set(key, value),
    removeItem: (key: string) => items.delete(key),
  });
  vi.stubGlobal("navigator", {
    locks: {
      request: async (
        name: string,
        options: { ifAvailable?: boolean },
        callback: (lock: unknown) => unknown,
      ) => {
        if (held.has(name) && options.ifAvailable) return callback(null);
        return callback({ name });
      },
    },
  });
});
afterEach(() => vi.unstubAllGlobals());

const fake = (replay: Record<string, unknown> = { outcome: "written" }) => {
  const calls: { call: string; args: Record<string, unknown> }[] = [];
  const hooks = new Set<() => Promise<unknown>>();
  let writes: (() => void)[] = [];
  const core: Core = {
    call: async (bytes) => {
      const { id, call, args } = decode(bytes) as {
        id: number;
        call: string;
        args: Record<string, unknown>;
      };
      calls.push({ call, args });
      switch (call) {
        case "open":
          return encode({ id, ok: { sync: null, richText: true } });
        case "spaces.get":
          return encode({ id, ok: args.space });
        case "richText.open":
          return encode({
            id,
            ok: {
              lease: 1,
              client: 77,
              clock: 0,
              writable: true,
              state: Y.encodeStateAsUpdate(new Y.Doc()),
              member: ME,
            },
          });
        case "richText.replay":
          return encode({ id, ok: replay });
        case "richText.write":
          await new Promise<void>((resolve) => writes.push(resolve));
          return encode({ id, ok: { change: "c" } });
        default:
          return encode({ id, ok: null });
      }
    },
    terminate: () => {},
    listen: () => {},
    onHide: (hook) => {
      hooks.add(hook);
      return () => hooks.delete(hook);
    },
  };
  return {
    core,
    calls,
    hide: () => [...hooks].map((hook) => hook()),
    answerWrites: () => {
      const now = writes;
      writes = [];
      for (const go of now) go();
    },
  };
};

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
const open = (core: Core) =>
  connect(core, { model, lock, inMemory: true } as never);

test("nc.open replays the outbox's entries before it resolves", async () => {
  const key = outboxKey("default", target, 70);
  items.set(key, encodeEntry(ME, new Uint8Array([1, 2])));
  const { core, calls } = fake();
  await open(core);
  expect(calls.find((c) => c.call === "richText.replay")?.args).toEqual({
    ...target,
    client: 70,
    update: new Uint8Array([1, 2]),
    member: ME,
  });
  expect(items.has(key)).toBe(false);
});

test("a hidden page puts the unanswered edit into the entry at once, and the answer deletes it", async () => {
  const { core, hide, answerWrites } = fake();
  const db = await open(core);
  const space = await db.spaces.get(SPACE);
  const body = await space.richText(model.notes, NOTE, "body");
  const root = body.doc.getXmlFragment("default");
  body.doc.transact(() => root.insert(0, [new Y.XmlText("Typed")]));
  const key = outboxKey("default", target, 77);
  const written = hide();
  const entry = JSON.parse(items.get(key) ?? "null");
  expect(entry).toMatchObject({ v: 1, member: ME });
  const doc = new Y.Doc();
  Y.applyUpdate(
    doc,
    Uint8Array.from(atob(entry.update), (c) => c.charCodeAt(0)),
  );
  expect(doc.getXmlFragment("default").toString()).toBe("Typed");
  await settle();
  answerWrites();
  await Promise.all(written);
  await settle();
  expect(items.has(key)).toBe(false);
});

test("a binding opens avoiding the client ids of entries another page holds", async () => {
  const key = outboxKey("default", target, 70);
  items.set(key, encodeEntry(ME, new Uint8Array([1])));
  const { core, calls } = fake();
  const db = await open(core);
  held.add(key);
  const space = await db.spaces.get(SPACE);
  await space.richText(model.notes, NOTE, "body");
  expect(calls.find((c) => c.call === "richText.open")?.args).toMatchObject({
    avoid: [70],
  });
  expect(items.has(key)).toBe(true);
});

test("an entry the core could not write shows in db.durability's droppedEdits", async () => {
  items.set(
    outboxKey("default", target, 70),
    encodeEntry(ME, new Uint8Array([1])),
  );
  const { core } = fake({ outcome: "clientIdTaken" });
  const db = await open(core);
  expect(db.durability.current().droppedEdits).toEqual([
    { ...target, reason: "clientIdTaken" },
  ]);
});

test("without an outbox entry, droppedEdits is empty", async () => {
  const { core } = fake();
  const db = await open(core);
  expect(db.durability.current().droppedEdits).toEqual([]);
});
