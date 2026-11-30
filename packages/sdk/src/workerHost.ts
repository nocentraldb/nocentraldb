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

/** A worker on its way back from a closed database; `take`, once an open waits for it, gets it when it is idle, or undefined when it ended. */
type Stopping = { take?: (worker: WorkerLike | undefined) => void };

/** Starts the core in a worker: one that an earlier database gave back, or a new one from `spawn`. */
export const workers = (spawn: () => WorkerLike) => {
  const idle = new Set<WorkerLike>();
  // Workers still giving their database back: `db.close()` resolves before
  // they are done, so the next open waits for one instead of starting a
  // new worker, which would need the network. A new worker waits for the
  // same moment anyway, for the worker lock (NOC-352).
  const stopping: Stopping[] = [];

  /** Keeps `worker` for the next open; one that fails while it waits is dropped. */
  const park = (worker: WorkerLike) => {
    idle.add(worker);
    worker.onmessage = null;
    worker.onerror = () => idle.delete(worker);
  };

  /** Hands a worker that stopped to the open waiting for it, or keeps it for the next one. */
  const stopped = (entry: Stopping, worker: WorkerLike | undefined) => {
    const at = stopping.indexOf(entry);
    if (at !== -1) stopping.splice(at, 1);
    if (entry.take) entry.take(worker);
    else if (worker) park(worker);
  };

  return (): Core => {
    let worker: WorkerLike | undefined;
    // Requests sent before this open has its worker, while it waits for
    // one that is stopping.
    const early: Uint8Array[] = [];
    // A reused worker's requests, copied until its first answer, so that
    // a new worker can take them over when it turns out `stale`.
    let unconfirmed: Uint8Array[] | undefined;
    const waiting: ((answer: Uint8Array) => void)[] = [];
    let failed: Error | undefined;
    // Set once this open gave the worker back: a later call must not reach
    // the database the next open runs in it.
    let given = false;
    // Where this open's worker reports once it gave the database back.
    let leaving: Stopping | undefined;
    const failing: ((error: Error) => void)[] = [];
    // Events before `connect` listens, such as the first `relay` ask while
    // the database opens, are held for it (NOC-571).
    const events = heldEvents();
    const send = (request: Uint8Array) => {
      if (worker === undefined) return void early.push(request);
      unconfirmed?.push(request.slice());
      worker.postMessage(request, [request.buffer]);
    };
    const closedNow = () => {
      const closed = new NcError("closed", texts.DATABASE_CLOSED);
      for (const fail of failing.splice(0)) fail(closed);
      waiting.length = 0;
    };
    // The worker sends `{answer}` for each request, in order, `{event}`
    // for what the core reports unasked, `{stopped}` once it gave the
    // database back, and `{stale}` when, reused, it could not open it.
    const bind = (bound: WorkerLike) => {
      bound.onmessage = (message: MessageEvent<FromWorker>) => {
        const { answer, event, stopped: done, stale } = message.data;
        if (stale) {
          // It ended without answering: a new worker runs what it took.
          const taken = unconfirmed ?? [];
          unconfirmed = undefined;
          if (given) {
            if (leaving) stopped(leaving, undefined);
            return closedNow();
          }
          attach(spawn(), false);
          for (const request of taken) send(request);
          return;
        }
        if (done !== undefined) {
          if (leaving) stopped(leaving, done === "idle" ? bound : undefined);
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
        if (leaving) stopped(leaving, undefined);
      };
    };
    /** Runs this open in `chosen`; `reused` when an earlier database used it. */
    const attach = (chosen: WorkerLike, reused: boolean) => {
      worker = chosen;
      unconfirmed = reused ? [] : undefined;
      bind(chosen);
      for (const request of early.splice(0)) send(request);
      if (given) chosen.postMessage(STOP);
    };

    const reused: WorkerLike | undefined = idle.values().next().value;
    const coming = reused === undefined ? stopping.shift() : undefined;
    if (reused !== undefined) {
      idle.delete(reused);
      attach(reused, true);
    } else if (coming !== undefined) {
      coming.take = (back) => {
        if (back !== undefined) attach(back, true);
        else attach(spawn(), false);
      };
    } else attach(spawn(), false);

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
        leaving = {};
        stopping.push(leaving);
        worker?.postMessage(STOP);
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
