// The network returning (NOC-757): when the page's `online` fires, or the
// page becomes visible again, the SDK tells the core with
// `sync.networkReturned`, which ends a wait between two attempts to reach
// the relay after 0–1 s of jitter and starts the backoff over
// (crates/nocentraldb/src/sync/run.rs). Against a fake core and a fake page.
import { afterEach, expect, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
const relay = "ws://127.0.0.1:7700";

type Listener = () => void;

/** A fake page: a global that fires `online`, and a document whose visibility changes. */
const fakePage = () => {
  const on = new Map<string, Set<Listener>>();
  const target = (prefix: string) => ({
    addEventListener: (type: string, l: Listener) => {
      const key = `${prefix}:${type}`;
      on.set(key, (on.get(key) ?? new Set()).add(l));
    },
    removeEventListener: (type: string, l: Listener) => {
      on.get(`${prefix}:${type}`)?.delete(l);
    },
  });
  const document = { visibilityState: "visible", ...target("document") };
  const global = globalThis as Record<string, unknown>;
  const saved = {
    document: global.document,
    addEventListener: global.addEventListener,
    removeEventListener: global.removeEventListener,
  };
  Object.assign(global, { document, ...target("global") });
  const fire = (key: string) => {
    for (const l of on.get(key) ?? []) l();
  };
  return {
    online: () => fire("global:online"),
    visibility: (state: "visible" | "hidden") => {
      document.visibilityState = state;
      fire("document:visibilitychange");
    },
    restore: () => Object.assign(global, saved),
  };
};

let page: ReturnType<typeof fakePage> | undefined;
afterEach(() => {
  page?.restore();
  page = undefined;
});

/** A fake core that answers every call and records its names. */
const fake = () => {
  const calls: string[] = [];
  const core: Core = {
    call: async (bytes) => {
      const { id, call } = decode(bytes) as { id: number; call: string };
      calls.push(call);
      if (call === "open") {
        return encode({
          id,
          ok: {
            sync: {
              connection: "offline",
              unconfirmed: 0,
              refused: 0,
              epochChanged: false,
              error: null,
            },
          },
        });
      }
      return encode({ id, ok: null });
    },
    terminate: () => {},
    listen: () => {},
  };
  const told = () => calls.filter((c) => c === "sync.networkReturned").length;
  return { core, told };
};

const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

test("the page's online event tells the core the network returned", async () => {
  page = fakePage();
  const { core, told } = fake();
  await connect(core, { model, lock, relay });
  page.online();
  await settled();
  expect(told()).toBe(1);
});

test("the page becoming visible tells the core, and becoming hidden does not", async () => {
  page = fakePage();
  const { core, told } = fake();
  await connect(core, { model, lock, relay });
  page.visibility("hidden");
  await settled();
  expect(told()).toBe(0);
  page.visibility("visible");
  await settled();
  expect(told()).toBe(1);
});

test("a database without a relay, or a closed one, tells the core nothing", async () => {
  page = fakePage();
  const local = fake();
  await connect(local.core, { model, lock });
  const synced = fake();
  const db = await connect(synced.core, { model, lock, relay });
  await db.close();
  page.online();
  page.visibility("visible");
  await settled();
  expect(local.told()).toBe(0);
  expect(synced.told()).toBe(0);
});
