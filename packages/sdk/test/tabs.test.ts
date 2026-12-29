// One tab owns a browser database, the others reach it (NOC-177; RFC 0006,
// "The browser"). Against fake Web Locks and fake workers, over Node's own
// BroadcastChannel, which carries messages between instances of one
// process as between tabs. Chromium runs the same with real tabs
// (scripts/sdk-browser/tabs.e2e.test.mjs).
import { expect, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import type { Core } from "../src/connect.ts";
import { type Platform, tabCore } from "../src/tabs.ts";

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

/** The account's identity the fake worker answers on open (RFC 0015). */
const IDENTITY = "ab".repeat(32);

/** A worker that answers like the bridge, logs each call, and answers the calls in `hold` only when `release` is called. */
const fakeWorker = (
  log: string[],
  hold: Set<string>,
  opens: Record<string, unknown>[] = [],
) => {
  let listener: ((event: Uint8Array) => void) | undefined;
  let stopped = false;
  const held: (() => void)[] = [];
  const core: Core = {
    call: async (bytes) => {
      const { id, call, args } = decode(bytes) as {
        id: number;
        call: string;
        args: Record<string, unknown>;
      };
      log.push(call);
      if (call === "open") opens.push(args);
      if (hold.has(call))
        return new Promise((resolve) => {
          held.push(() => resolve(encode({ id, ok: null })));
        });
      // Answered in a later task, as a worker's message is.
      if (call === "later.answered")
        return new Promise((resolve) => {
          setTimeout(() => resolve(encode({ id, ok: null })), 5);
        });
      switch (call) {
        case "open":
          return encode({
            id,
            ok: {
              sync: { connection: "none" },
              identity: IDENTITY,
              origin: "created",
            },
          });
        case "spaces.list":
          return encode({ id, ok: [] });
        case "write":
          return encode({ id, ok: { change: "c", ids: [] } });
        default:
          return encode({ id, ok: null });
      }
    },
    terminate: () => {
      stopped = true;
    },
    listen: (given) => {
      listener = given;
    },
  };
  return {
    core,
    stopped: () => stopped,
    release: () => {
      for (const answer of held.splice(0)) answer();
    },
    emit: (event: Record<string, unknown>) => listener?.(encode(event)),
  };
};

let counter = 0;
/** A fresh origin: its locks, and the tabs opened in it. */
const origin = () => {
  counter += 1;
  const name = `test-${counter}`;
  const locks = fakeLocks();
  /** A tab: its core, the calls its own worker got, the events it heard, whether its worker stopped, and its page, which a test hides and shows. */
  const tab = async (hold = new Set<string>(), { hidden = false } = {}) => {
    const log: string[] = [];
    const opens: Record<string, unknown>[] = [];
    const heard: unknown[] = [];
    let worker: ReturnType<typeof fakeWorker> | undefined;
    let visible = !hidden;
    const watchers: ((visible: boolean) => void)[] = [];
    const page = {
      visible: () => visible,
      onVisibility: (listener: (visible: boolean) => void) => {
        watchers.push(listener);
      },
    };
    const show = (now: boolean) => {
      visible = now;
      for (const watcher of watchers) watcher(now);
    };
    const core = await tabCore(name, {
      page,
      locks,
      channel: (channel) =>
        new BroadcastChannel(channel) as unknown as ReturnType<
          Platform["channel"]
        >,
      startWorker: () => {
        worker = fakeWorker(log, hold, opens);
        return worker.core;
      },
    });
    core.listen((bytes) => heard.push(decode(bytes)));
    return {
      core,
      log,
      opens,
      heard,
      worker: () => worker,
      hide: () => show(false),
      show: () => show(true),
    };
  };
  return { tab };
};

let id = 0;
const ask = async (
  core: Core,
  call: string,
  args: Record<string, unknown> = {},
) => {
  id += 1;
  return decode(await core.call(encode({ id, call, args }))) as {
    ok?: unknown;
    error?: { code: string; message: string };
  };
};

const LOCK = '{"model":{"id":"aa"}}';
const settle = () => new Promise((resolve) => setTimeout(resolve, 20));
const until = async (check: () => boolean) => {
  for (let i = 0; i < 200 && !check(); i += 1) await settle();
  expect(check()).toBe(true);
};

test("the first tab owns the database, and a second reaches it through the first", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  expect((await ask(second.core, "open", { lock: LOCK })).ok).toEqual({
    sync: { connection: "none" },
    identity: IDENTITY,
    origin: "created",
  });
  expect((await ask(second.core, "spaces.list")).ok).toEqual([]);
  expect(first.log).toEqual(["open", "spaces.list"]);
  expect(second.log).toEqual([]);
});

test("every event of the owner's core reaches every tab", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  await ask(second.core, "open", { lock: LOCK });
  first.worker()?.emit({ event: "folded", folds: [] });
  await until(() => second.heard.length === 1);
  expect(first.heard).toEqual([{ event: "folded", folds: [] }]);
  expect(second.heard).toEqual([{ event: "folded", folds: [] }]);
});

test("a tab that opens with another lock is refused with modelRefused", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  const answer = await ask(second.core, "open", {
    lock: '{"model":{"id":"bb"}}',
  });
  expect(answer.error?.code).toBe("modelRefused");
});

test("when the owner closes, the next tab opens the database with its own request and tells the others", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  await ask(second.core, "open", { lock: LOCK });
  const third = await tab();
  await ask(third.core, "open", { lock: LOCK });
  await ask(first.core, "close");
  first.core.terminate();
  await until(() => second.log.includes("open"));
  expect((await ask(third.core, "spaces.list")).ok).toEqual([]);
  expect(second.log).toEqual(["open", "spaces.list"]);
  await until(() =>
    third.heard.some(
      (event) => (event as { event: string }).event === "reopened",
    ),
  );
  // With the account its open answered (NOC-1070).
  expect(second.heard).toContainEqual({
    event: "reopened",
    sync: { connection: "none" },
    identity: IDENTITY,
    origin: "created",
  });
});

test("a write in flight when the owner goes away fails, and the new owner never runs it", async () => {
  const { tab } = origin();
  const first = await tab(new Set(["write", "spaces.list"]));
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  await ask(second.core, "open", { lock: LOCK });
  const write = ask(second.core, "write", { space: "s", ops: [] });
  const read = ask(second.core, "spaces.list");
  await until(() => first.log.includes("spaces.list"));
  first.core.terminate();
  const failed = await write.catch((error) => error);
  expect(failed.code).toBe("storageFailed");
  expect((await read).ok).toEqual([]);
  expect(second.log).toEqual(["open", "spaces.list"]);
  expect(first.log.filter((call) => call === "write")).toEqual(["write"]);
});

for (const call of [
  "members.add",
  "members.remove",
  "members.setRole",
  "space.leave",
  "account.pair",
  "account.completePairing",
  "account.removeMember",
  "account.pairThroughRelay",
  "account.challengePairing",
  "account.acceptPairing",
]) {
  test(`${call} in flight when the owner goes away fails, and the new owner never runs it`, async () => {
    const { tab } = origin();
    const first = await tab(new Set([call]));
    await ask(first.core, "open", { lock: LOCK });
    const second = await tab();
    await ask(second.core, "open", { lock: LOCK });
    const changed = ask(second.core, call, { space: "s" });
    await until(() => first.log.includes(call));
    first.core.terminate();
    const failed = await changed.catch((error) => error);
    expect(failed.code).toBe("storageFailed");
    expect(second.log).toEqual(["open"]);
  });
}

test("closing a follower ends only its own connection", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  await ask(second.core, "open", { lock: LOCK });
  await ask(second.core, "close");
  second.core.terminate();
  expect(first.log).toEqual(["open"]);
  expect((await ask(first.core, "spaces.list")).ok).toEqual([]);
});

test("a follower's open names the owner's relay, which serves every tab, and the account's identity and origin", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK, relay: "ws://owner" });
  const second = await tab();
  const answer = await ask(second.core, "open", {
    lock: LOCK,
    relay: "ws://follower",
  });
  expect(answer.ok).toEqual({
    sync: { connection: "none" },
    identity: IDENTITY,
    origin: "created",
    relay: "ws://owner",
  });
});

test("an open held while no tab owned the database names the account its own core answered as it takes over", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  second.hide();
  first.hide();
  await settle();
  const answer = await ask(second.core, "open", { lock: LOCK });
  expect(answer.ok).toEqual({
    sync: { connection: "none" },
    identity: IDENTITY,
    origin: "created",
  });
});

test("a follower's open names the relay the owner's relay function last gave (NOC-496)", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK, relay: true });
  await ask(first.core, "relay.answer", {
    request: 1,
    relay: "wss://owner/prod?token=t1",
  });
  const second = await tab();
  const answer = await ask(second.core, "open", { lock: LOCK });
  expect(answer.ok).toMatchObject({ relay: "wss://owner/prod?token=t1" });
});

// NOC-332: a phone freezes a hidden tab but leaves it the lock, so the
// owner gives up the database when its page is hidden, and the visible tab
// takes over.

test("a hidden owner gives up the database, and the visible tab takes it over and runs its write", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  await ask(second.core, "open", { lock: LOCK });
  first.hide();
  await until(() => second.log.includes("open"));
  expect((await ask(second.core, "write", { space: "s", ops: [] })).ok).toEqual(
    {
      change: "c",
      ids: [],
    },
  );
  expect(second.log).toContain("write");
  expect(first.log).not.toContain("write");
});

test("a hidden owner first answers the calls it already took", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  await ask(second.core, "open", { lock: LOCK });
  const write = ask(second.core, "write", { space: "s", ops: [] });
  await until(() => first.log.includes("write"));
  first.hide();
  expect((await write).ok).toEqual({ change: "c", ids: [] });
  expect(second.log.filter((call) => call === "write")).toEqual([]);
});

// NOC-425: a closed BroadcastChannel throws on postMessage, which the page
// saw as an error after `db.close()`.
test("an owner that closes while its worker still answers or reports posts nothing more", async () => {
  const { tab } = origin();
  const first = await tab(new Set(["write"]));
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  await ask(second.core, "open", { lock: LOCK });
  // Node's process, which the SDK's types leave out (they are the browser's).
  const process = (
    globalThis as unknown as {
      process: {
        on(event: string, listener: (reason: unknown) => void): void;
        off(event: string, listener: (reason: unknown) => void): void;
      };
    }
  ).process;
  const unhandled: unknown[] = [];
  const note = (reason: unknown) => unhandled.push(reason);
  process.on("unhandledRejection", note);
  try {
    void ask(second.core, "write", { space: "s", ops: [] }).catch(() => {});
    await until(() => first.log.includes("write"));
    first.core.terminate();
    first.worker()?.release();
    expect(() =>
      first.worker()?.emit({ event: "folded", folds: [] }),
    ).not.toThrow();
    await settle();
    expect(unhandled).toEqual([]);
  } finally {
    process.off("unhandledRejection", note);
  }
});

test("a hidden tab does not take the database over; a visible one does", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  const hidden = await tab();
  await ask(hidden.core, "open", { lock: LOCK });
  hidden.hide();
  const visible = await tab();
  await ask(visible.core, "open", { lock: LOCK });
  first.hide();
  await until(() => visible.log.includes("open"));
  expect(hidden.log).not.toContain("open");
});

test("with every tab hidden, a tab that calls takes the database over", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  await ask(second.core, "open", { lock: LOCK });
  second.hide();
  first.hide();
  expect((await ask(second.core, "spaces.list")).ok).toEqual([]);
  expect(second.log).toContain("open");
});

test("an owner shown again takes the database back when no other tab holds it", async () => {
  const { tab } = origin();
  const only = await tab();
  await ask(only.core, "open", { lock: LOCK });
  only.hide();
  await settle();
  only.show();
  expect((await ask(only.core, "spaces.list")).ok).toEqual([]);
  expect(only.log.filter((call) => call === "open")).toEqual(["open", "open"]);
});

// NOC-1063: a hidden tab that takes the database over only to answer its
// calls gives it up again at once; its core waits before it connects, so
// that it opens no connection the tab would cut before its hello.
test("a tab that takes the database over while hidden asks its core to wait 2 s before it connects", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  await ask(second.core, "open", { lock: LOCK });
  second.hide();
  first.hide();
  await ask(second.core, "spaces.list");
  expect(second.opens).toHaveLength(1);
  expect(second.opens[0]?.connectAfter).toBe(2000);
  expect(second.opens[0]?.lock).toEqual(LOCK);
});

/** Calls `call` on `core` one after the other, without a pause, until the answered function is called. */
const calling = (core: Core, call = "later.answered") => {
  let on = true;
  const done = (async () => {
    while (on) await ask(core, call);
  })();
  return async () => {
    on = false;
    await Promise.race([done, new Promise((r) => setTimeout(r, 500))]);
  };
};

// NOC-1073: a hidden tab that took the database over waits for its own
// calls only: another tab's call ends the wait at once, as the hidden tab
// gave the database up at once before.
test("a visible tab that calls without a pause gets the database from a hidden owner that calls without a pause", async () => {
  const { tab } = origin();
  const hidden = await tab(new Set(["held.call"]));
  await ask(hidden.core, "open", { lock: LOCK });
  hidden.hide();
  await settle();
  // A call of the hidden page's own takes the database over, and waits.
  void ask(hidden.core, "held.call");
  await until(() => hidden.log.includes("held.call"));
  const visible = await tab();
  await ask(visible.core, "open", { lock: LOCK });
  // The hidden page goes on calling without a pause, too.
  const stopHidden = calling(hidden.core);
  await settle();
  hidden.worker()?.release();
  await settle();
  const stopVisible = calling(visible.core);
  const start = Date.now();
  for (let i = 0; i < 100 && !visible.log.includes("later.answered"); i += 1)
    await settle();
  const took = Date.now() - start;
  await stopVisible();
  await stopHidden();
  expect(visible.log).toContain("later.answered");
  expect(took).toBeLessThan(1000);
});

// NOC-1073: and 2 s at the latest, the wait of a core opened while hidden
// before it connects (NOC-1063), so such a tab opens no connection.
test("a hidden tab that took the database over and calls without a pause gives it up after 2 s", async () => {
  const { tab } = origin();
  const only = await tab(new Set(["held.call"]));
  await ask(only.core, "open", { lock: LOCK });
  only.hide();
  await settle();
  void ask(only.core, "held.call");
  await until(() => only.log.includes("held.call"));
  const first = only.worker();
  const start = Date.now();
  const stop = calling(only.core);
  await settle();
  first?.release();
  for (let i = 0; i < 200 && first?.stopped() !== true; i += 1) await settle();
  const took = Date.now() - start;
  await stop();
  expect(first?.stopped()).toBe(true);
  expect(took).toBeGreaterThanOrEqual(1500);
  expect(took).toBeLessThan(3000);
});

// NOC-1073: a tab's worker held what a rich-text binding leased, so the
// binding learns when the tab gives the database up, also when the next
// owner opens it without a takeover of its own.
test("a tab that gives the database up says so to its listeners", async () => {
  const { tab } = origin();
  const only = await tab();
  await ask(only.core, "open", { lock: LOCK });
  let gaveUp = 0;
  only.core.onGaveUp?.(() => {
    gaveUp += 1;
  });
  only.hide();
  await settle();
  expect(gaveUp).toBe(1);
  await ask(only.core, "spaces.list");
  await until(() => only.worker()?.stopped() === true);
  expect(gaveUp).toBe(2);
});

// NOC-1073: a hidden tab that took the database over for its own calls
// keeps it until a turn of the event loop passed with none of its calls in
// flight, so a call it makes as the answer of the one before comes, such
// as a binding's write after it renewed its lease, runs in the same core.
test("a hidden tab that took the database over runs a call it makes on an answer in the same worker", async () => {
  const { tab } = origin();
  const only = await tab();
  await ask(only.core, "open", { lock: LOCK });
  only.hide();
  await settle();
  const first = only.worker();
  await ask(only.core, "spaces.list").then(() => ask(only.core, "spaces.list"));
  expect(only.log.filter((call) => call === "open")).toEqual(["open", "open"]);
  expect(only.log.filter((call) => call === "spaces.list")).toHaveLength(2);
  expect(only.worker()).not.toBe(first);
  await until(() => only.worker()?.stopped() === true);
});

test("a tab that takes the database over while visible, or opens it, asks for no wait", async () => {
  const { tab } = origin();
  const only = await tab();
  await ask(only.core, "open", { lock: LOCK });
  only.hide();
  await settle();
  only.show();
  await ask(only.core, "spaces.list");
  expect(only.opens).toHaveLength(2);
  expect(only.opens.map((args) => args.connectAfter)).toEqual([
    undefined,
    undefined,
  ]);
});

test("a tab that opens the database while hidden asks its core to wait 2 s before it connects", async () => {
  const { tab } = origin();
  const only = await tab(new Set(), { hidden: true });
  await ask(only.core, "open", { lock: LOCK });
  expect(only.opens[0]?.connectAfter).toBe(2000);
});

test("an owner with no call in flight gives the database up inside the hide handler, before a phone can freeze it", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  first.hide();
  // No await: a frozen page runs nothing after its visibilitychange handler.
  expect(first.worker()?.stopped()).toBe(true);
});

test("the worker's wait for another tab's storage reaches only its own tab, never the others", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  await ask(second.core, "open", { lock: LOCK });
  first.worker()?.emit({ event: "waitingForTab", waiting: true });
  first.worker()?.emit({ event: "folded", folds: [] });
  await until(() => second.heard.length === 1);
  expect(first.heard).toEqual([
    { event: "waitingForTab", waiting: true },
    { event: "folded", folds: [] },
  ]);
  expect(second.heard).toEqual([{ event: "folded", folds: [] }]);
});

// NOC-648: what a page writes as it goes hidden, such as a rich-text
// binding's unwritten edits, reaches the worker before the tab gives the
// database up. A page that goes away for good (a reload, a closed tab)
// runs no later owner, so a write queued for one is lost.

test("a hide hook's write reaches the owner's own worker before it stops", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  let written: Promise<unknown> | undefined;
  first.core.onHide?.(() => {
    written = ask(first.core, "write", { space: "s", ops: [] });
    return written;
  });
  first.hide();
  expect(((await written) as { ok?: unknown }).ok).toEqual({
    change: "c",
    ids: [],
  });
  expect(first.log).toEqual(["open", "write"]);
  await until(() => first.worker()?.stopped() === true);
});

test("an owner whose hide hooks write nothing still gives the database up before the page can freeze", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  first.core.onHide?.(async () => {});
  first.hide();
  // Only microtasks run before a phone freezes the page.
  await Promise.resolve();
  await Promise.resolve();
  await Promise.resolve();
  expect(first.worker()?.stopped()).toBe(true);
});

test("a hide hook whose page is shown again before its write is answered keeps the database", async () => {
  const { tab } = origin();
  const first = await tab(new Set(["write"]));
  await ask(first.core, "open", { lock: LOCK });
  first.core.onHide?.(() => ask(first.core, "write", { space: "s", ops: [] }));
  first.hide();
  await until(() => first.log.includes("write"));
  first.show();
  first.worker()?.release();
  await settle();
  expect(first.worker()?.stopped()).toBe(false);
  expect(first.log).toEqual(["open", "write"]);
});

test("a follower's hide hook sends its write to the owner", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  const second = await tab();
  await ask(second.core, "open", { lock: LOCK });
  let written: Promise<unknown> | undefined;
  second.core.onHide?.(() => {
    written = ask(second.core, "write", { space: "s", ops: [] });
    return written;
  });
  second.hide();
  expect(((await written) as { ok?: unknown }).ok).toEqual({
    change: "c",
    ids: [],
  });
  expect(first.log).toContain("write");
});

test("a hook removed is not called on hide", async () => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  let called = 0;
  const stop = first.core.onHide?.(async () => {
    called += 1;
  });
  stop?.();
  first.hide();
  expect(called).toBe(0);
  expect(first.worker()?.stopped()).toBe(true);
});

// NOC-716: a tab that gave the database up reaches an owner that opened
// it fresh, and that owner refuses its calls when its lock differs (RFC
// 0006, "The browser": "the other tabs send their reads and writes to
// it"; "A tab whose lock differs from the owner's is refused with
// `modelRefused`").

/** A tab that owned the database and gave it up, and a tab that then opened it fresh with `lock`. */
const afterFreshOwner = async (lock: string) => {
  const { tab } = origin();
  const first = await tab();
  await ask(first.core, "open", { lock: LOCK });
  first.hide();
  await until(() => first.worker()?.stopped() === true);
  const second = await tab();
  await ask(second.core, "open", { lock });
  return { first, second };
};

test("a tab that gave the database up sends its calls to an owner that opened it fresh", async () => {
  const { first, second } = await afterFreshOwner(LOCK);
  expect((await ask(first.core, "spaces.list")).ok).toEqual([]);
  expect((await ask(first.core, "write", { space: "s", ops: [] })).ok).toEqual({
    change: "c",
    ids: [],
  });
  expect(second.log).toEqual(["open", "spaces.list", "write"]);
});

test("a tab whose lock differs from an owner that opened fresh is refused with modelRefused, and its calls do not run", async () => {
  const { first, second } = await afterFreshOwner(
    '{"model":{"id":"aa","version":2}}',
  );
  for (const [call, args] of [
    ["spaces.list", {}],
    ["write", { space: "s", ops: [] }],
  ] as const) {
    const answer = await ask(first.core, call, args);
    expect(answer.error?.code).toBe("modelRefused");
    expect(answer.error?.message).toBe(
      "another tab has this database open with another lock",
    );
  }
  expect(second.log).toEqual(["open"]);
});
