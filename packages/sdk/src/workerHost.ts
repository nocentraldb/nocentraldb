// The page's side of the worker that runs the core (RFC 0009, "Open and
// close"): it starts the worker shipped next to this module, sends it one
// bridge request at a time and hands back its answers, in order, and its
// events. Asked to end, it lets the worker give the database's storage back
// itself first (NOC-352). Internal: `connect` and the tabs layer reach it as
// a `Core`.
//
// The page keeps a worker that gave its database back and opens the next
// database in it (NOC-698): WebKit does not take a worker's script from its
// cache when offline, not even in the same page, so a new worker for each
// open meant a loaded page could not reopen its data without network. A
// worker whose core failed ends instead (NOC-426), and the next open starts
// a new one. A reused worker that still cannot open the storage after its
// retries, as when the browser dropped the pool's directory under it
// (NOC-445), says it is `stale` and ends, and the page sends that open to a
// new worker, which needs the network as every open did before. The page
// holds no more idle workers than it once had open at the same time.

import type { Core } from "./connect.ts";
import { NcError } from "./error.ts";
import { heldEvents } from "./heldEvents.ts";
import * as texts from "./texts.ts";

/** What the page sends the worker, besides bridge requests, to give its database back (worker.ts). */
const STOP = "stop";

/** A worker as the page reaches it: the browser's, or a test's fake. */
export interface WorkerLike {
  postMessage(message: unknown, transfer?: Transferable[]): void;
  onmessage: ((message: MessageEvent) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
}

/** What the worker sends the page: an answer, an event, once stopped whether it is `idle` for the next open or `ended`, or, reused, that it could not open the storage and ended (`stale`). */
type FromWorker = {
  answer?: Uint8Array;
  event?: Uint8Array;
  stopped?: "idle" | "ended";
  stale?: true;
};

/** Starts the core in a worker: one that an earlier database gave back, or a new one from `spawn`. */
export const workers = (spawn: () => WorkerLike) => {
  const idle = new Set<WorkerLike>();

  /** Keeps `worker` for the next open; one that fails while it waits is dropped. */
  const park = (worker: WorkerLike) => {
    idle.add(worker);
    worker.onmessage = null;
    worker.onerror = () => idle.delete(worker);
  };

  return (): Core => {
    const reused: WorkerLike | undefined = idle.values().next().value;
    if (reused !== undefined) idle.delete(reused);
    let worker = reused ?? spawn();
    // A reused worker's requests, copied until its first answer, so that
    // a new worker can take them over when it turns out `stale`.
    let unconfirmed: Uint8Array[] | undefined = reused && [];
    const waiting: ((answer: Uint8Array) => void)[] = [];
    let failed: Error | undefined;
    // Set once this open gave the worker back: a later call must not reach
    // the database the next open runs in it.
    let given = false;
    const failing: ((error: Error) => void)[] = [];
    // Events before `connect` listens, such as the first `relay` ask while
    // the database opens, are held for it (NOC-571).
    const events = heldEvents();
    // The worker sends `{answer}` for each request, in order, `{event}`
    // for what the core reports unasked, and `{stopped}` once it gave the
    // database back.
    const send = (request: Uint8Array) => {
      unconfirmed?.push(request.slice());
      worker.postMessage(request, [request.buffer]);
    };
    const bind = (bound: WorkerLike) => {
      bound.onmessage = (message: MessageEvent<FromWorker>) => {
        const { answer, event, stopped, stale } = message.data;
        if (stale) {
          // It ended without answering: a new worker runs what it took.
          const taken = unconfirmed ?? [];
          unconfirmed = undefined;
          if (given) {
            const closed = new NcError("closed", texts.DATABASE_CLOSED);
            for (const fail of failing.splice(0)) fail(closed);
            waiting.length = 0;
            return;
          }
          worker = spawn();
          bind(worker);
          for (const request of taken) send(request);
          return;
        }
        if (stopped !== undefined) {
          if (stopped === "idle") park(bound);
          return;
        }
        if (event !== undefined) {
          events.emit(event);
          return;
        }
        unconfirmed = undefined;
        failing.shift();
        if (answer !== undefined) waiting.shift()?.(answer);
      };
      bound.onerror = (event) => {
        failed = new NcError(
          "storageFailed",
          texts.workerFailed(event.message),
        );
        for (const fail of failing.splice(0)) fail(failed);
        waiting.length = 0;
      };
    };
    bind(worker);
    return {
      call: (request) =>
        new Promise((resolve, reject) => {
          if (given) {
            return reject(new NcError("closed", texts.DATABASE_CLOSED));
          }
          if (failed) return reject(failed);
          waiting.push(resolve);
          failing.push(reject);
          send(request);
        }),
      // The worker answers what it took, gives the database's storage back
      // and says whether it waits for the next open or ended (NOC-352,
      // worker.ts). Never ended from here, not even late: the browser
      // would free its storage after the lock passes on, and the next
      // tab's open would fail.
      terminate: () => {
        if (given) return;
        given = true;
        worker.postMessage(STOP);
      },
      listen: events.listen,
    };
  };
};

/** The worker that runs the core, shipped next to this module. */
export const startWorker = workers(
  () =>
    new Worker(new URL("./worker.js", import.meta.url), {
      type: "module",
      name: "nocentraldb",
    }),
);
