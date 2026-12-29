// The fakes tabs.test.ts runs the tabs layer against: Web Locks for one
// origin, workers that answer like the bridge, and tabs over Node's own
// BroadcastChannel.
import { expect } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import type { Core } from "../src/connect.ts";
import { type Platform, tabCore } from "../src/tabs.ts";

/** Web Locks for one origin: a lock is held while its callback's promise runs, and queued requests get it in order. */
export const fakeLocks = (): Platform["locks"] => {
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
export const IDENTITY = "ab".repeat(32);

/** A worker that answers like the bridge, logs each call, and answers the calls in `hold` only when `release` is called. */
export const fakeWorker = (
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
export const origin = () => {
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
export const ask = async (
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

export const LOCK = '{"model":{"id":"aa"}}';
export const settle = () => new Promise((resolve) => setTimeout(resolve, 20));
export const until = async (check: () => boolean) => {
  for (let i = 0; i < 200 && !check(); i += 1) await settle();
  expect(check()).toBe(true);
};
