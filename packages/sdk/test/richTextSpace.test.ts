// `space.richText(collection, id, field)` (RFC 0013, "An editor: the
// binding"; NOC-461, 4c): it opens a binding through the bridge's
// `richText.open`, with the field's vocabulary from the lock (NOC-553), and
// pulls after each fold of the object; a core without rich text answers
// `notSupported` (Carsten, 2026-11-27, NOC-538 Q5). Against a fake core.
import { expect, test } from "vitest";
import * as Y from "yjs";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

const model = nc.model({
  notes: nc.collection({ title: nc.string(), body: nc.richText() }),
});
const vocabulary = { nodes: ["paragraph"], marks: ["bold"] };
const lock = {
  model: { id: "00112233445566778899aabbccddeeff" },
  collections: {
    notes: {
      fields: {
        body: { type: "ncdb/richText", rule: 1, since: 1, vocabulary },
      },
    },
  },
};
const SPACE = "0123456789abcdef0123456789abcdef";
const NOTE = "fedcba9876543210fedcba9876543210";

const fake = (richText: boolean) => {
  let listener: ((event: Uint8Array) => void) | undefined;
  const calls: { call: string; args: Record<string, unknown> }[] = [];
  const state = new Y.Doc();
  // Each open answers a new handle, as a new worker's would, and the
  // client id asked for, or `next.client` when none is asked for or the
  // one asked for is `taken`.
  let opens = 0;
  const next = { client: 77, taken: false };
  // Called on a write before it is answered; a non-null answer is the error.
  let onWrite: (args: Record<string, unknown>) => unknown = () => null;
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
          return encode({ id, ok: { sync: null, richText } });
        case "spaces.get":
          return encode({ id, ok: args.space });
        case "richText.open":
          opens += 1;
          return encode({
            id,
            ok: {
              lease: 3 + opens,
              client: next.taken
                ? next.client
                : ((args.client as number | undefined) ?? next.client),
              clock: 0,
              writable: true,
              state: Y.encodeStateAsUpdate(state),
            },
          });
        case "richText.write": {
          const error = onWrite(args);
          if (error) return encode({ id, error });
          Y.applyUpdate(state, args.update as Uint8Array);
          return encode({ id, ok: { change: "c" } });
        }
        case "richText.pull":
          return encode({
            id,
            ok: Y.encodeStateAsUpdate(state, args.stateVector as Uint8Array),
          });
        default:
          return encode({ id, ok: null });
      }
    },
    terminate: () => {},
    listen: (given) => {
      listener = given;
    },
  };
  const send = (message: Record<string, unknown>) =>
    listener?.(encode(message));
  return {
    core,
    calls,
    send,
    state,
    next,
    failWrites: (given: typeof onWrite) => {
      onWrite = given;
    },
  };
};

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

test("a core without rich text answers notSupported", async () => {
  const { core } = fake(false);
  const db = await connect(core, { model, lock, inMemory: true } as never);
  const space = await db.spaces.get(SPACE);
  await expect(space.richText(model.notes, NOTE, "body")).rejects.toMatchObject(
    { code: "notSupported" },
  );
});

test("it opens a binding on the field, with the lock's vocabulary", async () => {
  const { core, calls } = fake(true);
  const db = await connect(core, { model, lock, inMemory: true } as never);
  const space = await db.spaces.get(SPACE);
  const body = await space.richText(model.notes, NOTE, "body");
  expect(calls.find((c) => c.call === "richText.open")?.args).toEqual({
    space: SPACE,
    collection: "notes",
    id: NOTE,
    field: "body",
  });
  expect(body.doc.clientID).toBe(77);
  expect(body.writable).toBe(true);
  expect(body.vocabulary).toEqual(vocabulary);
  expect(body.status).toEqual({ status: "shown" });
});

test("a fold of the object pulls what the binding lacks; a fold of another does not", async () => {
  const { core, calls, send, state } = fake(true);
  const db = await connect(core, { model, lock, inMemory: true } as never);
  const space = await db.spaces.get(SPACE);
  const body = await space.richText(model.notes, NOTE, "body");
  const fold = (ids: string[]) =>
    send({
      event: "folded",
      folds: [
        {
          space: SPACE,
          collections: ["notes"],
          changes: [{ collection: "notes", ids, origin: "remote" }],
        },
      ],
    });
  fold(["00000000000000000000000000000000"]);
  await settle();
  expect(calls.filter((c) => c.call === "richText.pull")).toHaveLength(0);
  const p = new Y.XmlElement("paragraph");
  state.getXmlFragment("default").insert(0, [p]);
  fold([NOTE]);
  await settle();
  expect(calls.filter((c) => c.call === "richText.pull")).toHaveLength(1);
  expect(body.doc.getXmlFragment("default").toString()).toBe(
    "<paragraph></paragraph>",
  );
});

// Another worker took the database over (NOC-332), and the old one gave
// every lease back: the open binding opens again, asking for its own client
// id, and pulls what it missed under the new handle (NOC-647).
test("a reopened database opens the binding again under its own client id and pulls", async () => {
  const { core, calls, send, state } = fake(true);
  const db = await connect(core, { model, lock, inMemory: true } as never);
  const space = await db.spaces.get(SPACE);
  const body = await space.richText(model.notes, NOTE, "body");
  const p = new Y.XmlElement("paragraph");
  state.getXmlFragment("default").insert(0, [p]);
  send({ event: "reopened", sync: null });
  await settle();
  await settle();
  const opens = calls.filter((c) => c.call === "richText.open");
  expect(opens.map((c) => c.args.client)).toEqual([undefined, 77]);
  const pulls = calls.filter((c) => c.call === "richText.pull");
  expect(pulls.map((c) => [c.args.lease, c.args.client])).toEqual([[5, 77]]);
  expect(body.doc.getXmlFragment("default").toString()).toBe(
    "<paragraph></paragraph>",
  );
});

// A write the old worker never answered, which the new one refuses, is
// written again under the new lease, and the binding stays writable.
test("a write refused as another worker took over is written again under the new lease", async () => {
  const { core, calls, send, state, failWrites } = fake(true);
  const db = await connect(core, { model, lock, inMemory: true } as never);
  const space = await db.spaces.get(SPACE);
  const body = await space.richText(model.notes, NOTE, "body");
  failWrites((args) => {
    if (args.lease !== 4) return null;
    send({ event: "reopened", sync: null });
    return { code: "invalidValue", message: "no rich-text binding 4 is open" };
  });
  const p = new Y.XmlElement("paragraph");
  p.insert(0, [new Y.XmlText("Vor dem Wechsel")]);
  body.doc.getXmlFragment("default").insert(0, [p]);
  await (body as unknown as { hidden(): Promise<void> }).hidden();
  await settle();
  const writes = calls.filter((c) => c.call === "richText.write");
  expect(writes.map((c) => c.args.lease)).toEqual([4, 5]);
  expect(body.status).toEqual({ status: "shown" });
  expect(state.getXmlFragment("default").toString()).toBe(
    "<paragraph>Vor dem Wechsel</paragraph>",
  );
});

// Another binding took the client id meanwhile: the binding writes on
// under the client id its new lease holds.
test("a binding whose client id was taken meanwhile writes under its new lease's", async () => {
  const { core, calls, send, state, next } = fake(true);
  const db = await connect(core, { model, lock, inMemory: true } as never);
  const space = await db.spaces.get(SPACE);
  const body = await space.richText(model.notes, NOTE, "body");
  Object.assign(next, { client: 78, taken: true });
  send({ event: "reopened", sync: null });
  await settle();
  await settle();
  expect(body.doc.clientID).toBe(78);
  const p = new Y.XmlElement("paragraph");
  body.doc.getXmlFragment("default").insert(0, [p]);
  await (body as unknown as { hidden(): Promise<void> }).hidden();
  const write = calls.filter((c) => c.call === "richText.write").at(-1);
  expect([write?.args.lease, write?.args.client]).toEqual([5, 78]);
  expect([...state.store.clients.keys()]).toEqual([78]);
});

test("close gives the lease back and stops pulling", async () => {
  const { core, calls, send } = fake(true);
  const db = await connect(core, { model, lock, inMemory: true } as never);
  const space = await db.spaces.get(SPACE);
  const body = await space.richText(model.notes, NOTE, "body");
  await body.close();
  expect(calls.at(-1)).toEqual({
    call: "richText.close",
    args: { lease: 4, client: 77 },
  });
  send({
    event: "folded",
    folds: [
      {
        space: SPACE,
        collections: ["notes"],
        changes: [{ collection: "notes", ids: [NOTE], origin: "remote" }],
      },
    ],
  });
  await settle();
  expect(calls.filter((c) => c.call === "richText.pull")).toHaveLength(0);
});

test("hiding the page writes at once, and the guard checks deletions against the vocabulary", async () => {
  const listeners = new Map<string, () => void>();
  const page = {
    visibilityState: "visible",
    addEventListener: (type: string, listener: () => void) =>
      listeners.set(type, listener),
    removeEventListener: (type: string) => listeners.delete(type),
  };
  (globalThis as { document?: unknown }).document = page;
  try {
    const { core, calls, state } = fake(true);
    const callout = new Y.XmlElement("callout");
    const p = new Y.XmlElement("paragraph");
    state.getXmlFragment("default").insert(0, [p, callout]);
    const db = await connect(core, { model, lock, inMemory: true } as never);
    const space = await db.spaces.get(SPACE);
    const body = await space.richText(model.notes, NOTE, "body");
    const root = body.doc.getXmlFragment("default");
    (root.get(0) as Y.XmlElement).insert(0, [new Y.XmlText("Hi")]);
    page.visibilityState = "hidden";
    listeners.get("visibilitychange")?.();
    await settle();
    expect(calls.filter((c) => c.call === "richText.write")).toHaveLength(1);
    root.delete(1, 1);
    listeners.get("visibilitychange")?.();
    await settle();
    expect(calls.filter((c) => c.call === "richText.write")).toHaveLength(1);
    expect(body.status.status).toBe("notFullyShown");
    await body.close();
    expect(listeners.has("visibilitychange")).toBe(false);
  } finally {
    delete (globalThis as { document?: unknown }).document;
  }
});

// NOC-648: in a browser tab, the tabs layer gives the database up as the
// page is hidden; the binding writes through the core's hide hook, which
// the tabs layer calls first and whose write it waits for, not through a
// listener of its own that would run after the hand-over.
test("with a core that takes hide hooks, the binding writes through one, and its write is answered when the hook settles", async () => {
  // The page's listeners; the database's durability report adds its own.
  const listeners = new Set<() => void>();
  (globalThis as { document?: unknown }).document = {
    visibilityState: "visible",
    addEventListener: (_type: string, listener: () => void) =>
      listeners.add(listener),
    removeEventListener: (_type: string, listener: () => void) =>
      listeners.delete(listener),
  };
  try {
    const { core, calls } = fake(true);
    const hooks = new Set<() => Promise<unknown>>();
    const hooked = Object.assign(core, {
      onHide: (hook: () => Promise<unknown>) => {
        hooks.add(hook);
        return () => hooks.delete(hook);
      },
    });
    const db = await connect(hooked, { model, lock, inMemory: true } as never);
    const space = await db.spaces.get(SPACE);
    const before = listeners.size;
    const body = await space.richText(model.notes, NOTE, "body");
    expect(listeners.size).toBe(before);
    expect(hooks.size).toBe(1);
    const p = new Y.XmlElement("paragraph");
    p.insert(0, [new Y.XmlText("Typed just before")]);
    body.doc.getXmlFragment("default").insert(0, [p]);
    await Promise.all([...hooks].map((hook) => hook()));
    expect(calls.filter((c) => c.call === "richText.write")).toHaveLength(1);
    await body.close();
    expect(hooks.size).toBe(0);
  } finally {
    delete (globalThis as { document?: unknown }).document;
  }
});
