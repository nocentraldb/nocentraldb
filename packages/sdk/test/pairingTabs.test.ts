// Pairing calls across a tab takeover, over the tabs' own way to the core
// (tabs.ts) rather than a fake core (pairingTakeover.test.ts; NOC-1070).
// A call that no owner ran yet, held while none was known, runs in the
// core of the tab that takes the database over: its answer comes from that
// core, after `reopened`, and settles the call. Against fake Web Locks and
// fake workers, each counting its later calls from 1, over Node's own
// BroadcastChannel.
import { expect, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";
import { type Platform, tabCore } from "../src/tabs.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
const relay = "ws://127.0.0.1:7700";
const IDENTITY = "ab".repeat(32);
const UNTIL = 1_800_000_000_000;

const LATER = new Set([
  "account.requestPairing",
  "account.waitForPairing",
  "account.pairThroughRelay",
  "account.pairingChallenged",
  "account.pairingCompleted",
  "account.challengePairing",
  "account.withdrawPairing",
  "account.acceptPairing",
  "account.declinePairing",
  // Not a pairing call: it does not hold a hidden owner (NOC-1071).
  "files.keep",
]);

/** Web Locks for one origin: a lock is held while its callback's promise runs, and queued requests get it in order. */
const fakeLocks = (): Platform["locks"] => {
  const locks = new Map<string, { held: boolean; queue: (() => void)[] }>();
  return {
    request(name, options, callback) {
      const lock = locks.get(name) ?? { held: false, queue: [] };
      locks.set(name, lock);
      const run = async () => {
        lock.held = true;
        try {
          await callback({ name });
        } finally {
          lock.held = false;
          lock.queue.shift()?.();
        }
      };
      if (!lock.held) return run();
      if (options.ifAvailable) return Promise.resolve(callback(null));
      return new Promise((resolve, reject) => {
        const go = () => void run().then(resolve, reject);
        lock.queue.push(go);
        options.signal?.addEventListener("abort", () => {
          const at = lock.queue.indexOf(go);
          if (at >= 0) {
            lock.queue.splice(at, 1);
            reject(new Error("aborted"));
          }
        });
      });
    },
  };
};

/** A worker that answers like the bridge, one call after the other: a later call answers `{later: n}`, counted from 1, and `answer` sends its result as an event. */
const fakeWorker = (log: string[], opens: Record<string, unknown>[] = []) => {
  let listener: ((event: Uint8Array) => void) | undefined;
  let next = 0;
  const waiting: { n: number; call: string }[] = [];
  let line: Promise<unknown> = Promise.resolve();
  const answerOf = async (bytes: Uint8Array) => {
    const { id, call, args } = decode(bytes) as {
      id: number;
      call: string;
      args: Record<string, unknown>;
    };
    log.push(call);
    if (call === "open") opens.push(args);
    if (call === "open") {
      // Opening takes a while, as a worker's open of its storage does.
      await new Promise((resolve) => setTimeout(resolve, 60));
      return encode({
        id,
        ok: {
          sync: { connection: "none" },
          identity: IDENTITY,
          origin: "created",
        },
      });
    }
    if (LATER.has(call)) {
      next += 1;
      waiting.push({ n: next, call });
      return encode({ id, ok: { later: next } });
    }
    if (call === "account.followPairingRequests") {
      return encode({ id, ok: [] });
    }
    return encode({ id, ok: null });
  };
  const core: Core = {
    call: (bytes) => {
      const answer = line.then(() => answerOf(bytes));
      line = answer.catch(() => {});
      return answer;
    },
    terminate: () => {
      stopped = true;
    },
    listen: (given) => {
      listener = given;
    },
  };
  let stopped = false;
  const answer = (call: string, result: { ok?: unknown; error?: unknown }) => {
    for (const { n } of waiting.filter((w) => w.call === call)) {
      listener?.(encode({ event: "later", later: n, ...result }));
    }
  };
  return { core, answer, stopped: () => stopped };
};

let counter = 0;
/** A fresh origin, and its tabs: each a database connected through tabCore, the calls its own worker got, and its page. */
const origin = () => {
  counter += 1;
  const name = `pairing-tabs-${counter}`;
  const locks = fakeLocks();
  /** A tab; `pairingHold` shortens how long its hidden page keeps the database for a pairing call. */
  const tab = async (pairingHold?: number) => {
    const log: string[] = [];
    const opens: Record<string, unknown>[] = [];
    let worker: ReturnType<typeof fakeWorker> | undefined;
    let visible = true;
    const watchers: ((visible: boolean) => void)[] = [];
    const core = await tabCore(name, {
      page: {
        visible: () => visible,
        onVisibility: (listener) => {
          watchers.push(listener);
        },
      },
      locks,
      channel: (channel) =>
        new BroadcastChannel(channel) as unknown as ReturnType<
          Platform["channel"]
        >,
      startWorker: () => {
        worker = fakeWorker(log, opens);
        return worker.core;
      },
      ...(pairingHold === undefined ? {} : { pairingHold }),
    });
    const db = await connect(core, { model, lock, relay });
    const hide = () => {
      visible = false;
      for (const watcher of watchers) watcher(false);
    };
    return { db, core, log, opens, worker: () => worker, hide };
  };
  return { tab };
};

const settle = () => new Promise((resolve) => setTimeout(resolve, 20));
const until = async (check: () => boolean) => {
  for (let i = 0; i < 200 && !check(); i += 1) await settle();
  expect(check()).toBe(true);
};

/** Two tabs; the owner, the first, gives the database up as its page is hidden, and the visible second takes it over: a call it makes while it opens the database waits for no owner, and runs in its own core once it took over. */
const handedOver = async () => {
  const { tab } = origin();
  const first = await tab();
  const second = await tab();
  first.hide();
  await settle();
  return second;
};

const count = (log: string[], call: string) =>
  log.filter((c) => c === call).length;

test("a pairThroughRelay held while no tab owned the database runs in the core of the tab that takes over, and settles with its result", async () => {
  const second = await handedOver();
  const paired = second.db.account.pairThroughRelay({
    kind: "device",
    invitation: "ncdb-invite-1:00" as never,
  });
  paired.catch(() => {});
  await until(() => second.log.includes("account.pairThroughRelay"));
  await settle();
  second.worker()?.answer("account.pairThroughRelay", {
    ok: { added: [], askAdmins: [] },
  });
  expect(await paired).toEqual({ added: [], askAdmins: [] });
  expect(count(second.log, "account.pairThroughRelay")).toBe(1);
});

test("a requestPairing held while no tab owned the database is posted once, by the tab that takes over", async () => {
  const second = await handedOver();
  const asked = second.db.account.requestPairing({ identity: IDENTITY });
  asked.catch(() => {});
  await until(() => second.log.includes("account.requestPairing"));
  await settle();
  second.worker()?.answer("account.requestPairing", {
    ok: { request: 1, until: UNTIL },
  });
  const request = await asked;
  expect(request.until).toEqual(new Date(UNTIL));
  expect(count(second.log, "account.requestPairing")).toBe(1);
  request.completed.catch(() => {});
  request.challenged.catch(() => {});
});

test("a following tab reads the account's origin from the owner", async () => {
  const { tab } = origin();
  await tab();
  const second = await tab();
  expect(second.db.account.identity).toBe(IDENTITY);
  expect(second.db.account.origin).toBe("created");
});

/** A first tab that owns the database with a pairing request posted, whose `completed` and `challenged` wait, and a second tab beside it. */
const pairingWaits = async (pairingHold?: number) => {
  const { tab } = origin();
  const first = await tab(pairingHold);
  const second = await tab();
  const asked = first.db.account.requestPairing({ identity: IDENTITY });
  await until(() => first.log.includes("account.requestPairing"));
  await settle();
  first.worker()?.answer("account.requestPairing", {
    ok: { request: 1, until: UNTIL },
  });
  const request = await asked;
  request.completed.catch(() => {});
  request.challenged.catch(() => {});
  await until(() => first.log.includes("account.pairingCompleted"));
  return { first, second, request };
};

test("a hidden owner whose pairing call waits keeps the database and serves the other tabs, and gives it up once the call ended", async () => {
  const { first, second, request } = await pairingWaits();
  first.hide();
  await settle();
  await settle();
  expect(first.worker()?.stopped()).toBe(false);
  second.db.account.pairingRequests().subscribe(() => {});
  await until(() => first.log.includes("account.followPairingRequests"));
  expect(second.log).not.toContain("open");

  first.worker()?.answer("account.pairingCompleted", {
    ok: { notices: [], identity: IDENTITY, origin: "paired" },
  });
  first.worker()?.answer("account.pairingChallenged", {
    error: { code: "pairingExpired", message: "answered", reason: "answered" },
  });
  expect(await request.completed).toEqual({ notices: [] });
  await until(() => second.log.includes("open"));
  expect(first.worker()?.stopped()).toBe(true);
});

test("a hidden owner whose pairing call never ends gives the database up once the call's time is over", async () => {
  const { first, second } = await pairingWaits(300);
  first.hide();
  await settle();
  expect(first.worker()?.stopped()).toBe(false);
  await until(() => second.log.includes("open"));
  expect(first.worker()?.stopped()).toBe(true);
});

test("a call that waits for the relay but is not a pairing call does not keep a hidden owner's database", async () => {
  const { tab } = origin();
  const first = await tab();
  const second = await tab();
  await first.core.call(encode({ id: 900, call: "files.keep", args: {} }));
  first.hide();
  await until(() => second.log.includes("open"));
});

test("a page hidden before its pairing request is answered keeps the database for the calls that follow it", async () => {
  const { tab } = origin();
  const first = await tab();
  const second = await tab();
  const asked = first.db.account.requestPairing({ identity: IDENTITY });
  await until(() => first.log.includes("account.requestPairing"));
  first.hide();
  await settle();
  first.worker()?.answer("account.requestPairing", {
    ok: { request: 1, until: UNTIL },
  });
  const request = await asked;
  request.challenged.catch(() => {});
  await until(() => first.log.includes("account.pairingCompleted"));
  await settle();
  expect(first.worker()?.stopped()).toBe(false);
  expect(second.log).not.toContain("open");
  first.worker()?.answer("account.pairingCompleted", {
    ok: { notices: [], identity: IDENTITY, origin: "paired" },
  });
  first.worker()?.answer("account.pairingChallenged", {
    error: { code: "pairingExpired", message: "answered", reason: "answered" },
  });
  expect(await request.completed).toEqual({ notices: [] });
  await until(() => second.log.includes("open"));
});

test("a hidden page whose app asks again after each lapse gives the database up once its time since it was hidden is over", async () => {
  const { tab } = origin();
  const first = await tab(300);
  const second = await tab();
  let id = 1000;
  const wait = () =>
    first.core
      .call(encode({ id: ++id, call: "account.waitForPairing", args: {} }))
      .catch(() => {});
  await wait();
  const hidden = Date.now();
  first.hide();
  // Each wait lapses after 100 ms, and the app asks again at once: each
  // call alone would keep the database for its own 300 ms.
  let asking = true;
  const again = (async () => {
    while (asking) {
      await new Promise((resolve) => setTimeout(resolve, 100));
      first.worker()?.answer("account.waitForPairing", {
        error: { code: "pairingExpired", message: "lapsed", reason: "lapsed" },
      });
      await wait();
    }
  })();
  await until(() => second.log.includes("open"));
  const took = Date.now() - hidden;
  asking = false;
  await again;
  expect(took).toBeGreaterThanOrEqual(250);
  expect(took).toBeLessThan(1500);
  expect(first.worker()?.stopped()).toBe(true);
});

// NOC-1071 with NOC-1063: a hidden page's core waits 2 s before it
// connects, and a pairing call keeps its database past them, so that core
// connects and the request reaches the relay.
test("a pairing call keeps a hidden page's database past the 2 s its core waits before it connects", async () => {
  const { tab } = origin();
  const only = await tab();
  only.hide();
  await until(() => only.worker()?.stopped() === true);
  const asked = only.db.account.requestPairing({ identity: IDENTITY });
  asked.catch(() => {});
  await until(() => only.log.includes("account.requestPairing"));
  const taken = only.worker();
  expect(only.opens.at(-1)?.connectAfter).toBe(2000);
  await new Promise((resolve) => setTimeout(resolve, 2500));
  expect(taken?.stopped()).toBe(false);
  expect(only.worker()).toBe(taken);
});
