// NOC-830: once the owning tab's `db.close()` resolves, the database's Web
// Lock is free, so `nc.deleteDatabase` from another tab is no longer
// refused as owned by a tab. The Web Locks standard releases a lock in a
// step it enqueues on the origin's lock task queue: the promise of
// `navigator.locks.request` can resolve before the lock is free. The fake
// below does the same, so a close that answers once it let go of the lock,
// and not once the lock is free, fails here. Chromium, Firefox and WebKit
// run the same with real tabs (scripts/sdk-browser/deleteDatabase.e2e.test.mjs).
import { expect, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { deleteWith } from "../src/deleteWorker.ts";
import { nc } from "../src/index.ts";
import { type Platform, tabCore } from "../src/tabs.ts";

/**
 * Web Locks of one origin as a browser runs them: one lock manager, which
 * each tab reaches over a channel of its own. Each grant, release and query
 * a tab asks for reaches the manager after the channel's `latency`, in the
 * order the tab sent it; the channels of two tabs keep no order between
 * them, as two processes do not. A lock is released in a step sent once
 * its callback settles, and the request's promise resolves without waiting
 * for it; a query answers once the manager took every step its tab sent
 * before. Only `ifAvailable` requests are modelled: this test makes no other.
 */
const lockManager = () => {
  const held = new Set<string>();
  /** The Web Locks of a tab whose steps reach the manager after `latency` ms. */
  const tab = (latency: number): Required<Platform["locks"]> => {
    let sent: Promise<unknown> = Promise.resolve();
    const enqueue = <T>(step: () => T): Promise<T> => {
      const done = sent
        .then(() => new Promise((resolve) => setTimeout(resolve, latency)))
        .then(step);
      sent = done.catch(() => {});
      return done;
    };
    return locksOf(held, enqueue);
  };
  return { tab };
};

/** A tab's Web Locks, whose steps on the manager's `held` locks `enqueue` sends. */
const locksOf = (
  held: Set<string>,
  enqueue: <T>(step: () => T) => Promise<T>,
) => {
  const locks: Required<Platform["locks"]> = {
    request: async (name, options, callback) => {
      if (!options.ifAvailable) {
        throw new Error("the fake grants only ifAvailable requests");
      }
      const free = await enqueue(() => {
        if (held.has(name)) return false;
        held.add(name);
        return true;
      });
      if (!free) return callback(null);
      try {
        return await callback({ name });
      } finally {
        void enqueue(() => held.delete(name));
      }
    },
    query: () => enqueue(() => ({ held: [...held].map((name) => ({ name })) })),
  };
  return locks;
};

/** A worker that answers the calls `open` makes and every other one with null. */
const fakeWorker = (): Core => ({
  call: async (bytes) => {
    const { id, call } = decode(bytes) as { id: number; call: string };
    switch (call) {
      case "open":
        return encode({
          id,
          ok: { sync: { connection: "none" }, identity: "ab".repeat(32) },
        });
      case "invitation":
        return encode({ id, ok: { member: "cd".repeat(16) } });
      default:
        return encode({ id, ok: null });
    }
  },
  terminate: () => {},
  listen: () => {},
});

const model = nc.model({ tasks: nc.collection({ title: nc.string() }) });
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

test("once the owning tab's close resolves, another tab deletes the database", async () => {
  const manager = lockManager();
  const name = "closed-then-deleted";
  const core = await tabCore(name, {
    locks: manager.tab(20),
    channel: (channel) =>
      new BroadcastChannel(channel) as unknown as ReturnType<
        Platform["channel"]
      >,
    startWorker: fakeWorker,
  });
  const db = await connect(core, { model, lock, name } as never);

  await db.close();

  await expect(
    deleteWith({ name }, { locks: manager.tab(0), startWorker: fakeWorker }),
  ).resolves.toBeUndefined();
});
