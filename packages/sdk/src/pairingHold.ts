// The pairing calls an owner tab's worker took and has not ended yet
// (NOC-1071). A hidden page gives the database up at once (NOC-332), but
// the request of a new device lives only in the core that posted it, so a
// pairing that waits would end each time the person switches away, such as
// to another app on a phone. While one of these calls waits, the hidden
// page keeps the database and serves the other tabs, as an owner does, and
// gives it up once the last one ended, or once its time is over: a request
// lapses at the relay 10 minutes after it was posted, and the calls that
// wait on it are asked only after the relay took it. The time is read
// from the clock, so a page frozen past it gives the database up as soon
// as it runs again. Other calls that wait for the relay, such as
// `files.keep`, which can wait for days, never keep a hidden page's
// database. Internal: the package's entry does not reach it.

import { decode } from "./cbor.ts";

/** The pairing calls that answer `{later: n}` and end with a `later` event (crates/nocentraldb/src/bridge/pairing.rs). */
const PAIRING = new Set([
  "account.requestPairing",
  "account.waitForPairing",
  "account.pairThroughRelay",
  "account.pairingChallenged",
  "account.pairingCompleted",
  "account.challengePairing",
  "account.withdrawPairing",
  "account.acceptPairing",
  "account.declinePairing",
]);

/** How long a pairing call keeps a hidden page's database at most: the 10 minutes a request lives. */
export const PAIRING_HOLD = 10 * 60_000;

/** The pairing calls a worker is waiting on; `ended` runs once the last of them ended or its time is over. */
export const pairingWaitsOf = (hold: number, ended: () => void) => {
  // By the number the worker answered, until when each keeps the database.
  const waits = new Map<number, number>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** Runs `ended` once the page had its turn with none left: the call that ends lets the SDK ask the next one, such as pairingCompleted after requestPairing, in the tasks it runs at once. */
  const end = () => {
    if (waits.size > 0) return;
    setTimeout(() => {
      if (waits.size === 0) ended();
    }, 0);
  };
  const arm = () => {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
    if (waits.size === 0) return;
    const first = Math.min(...waits.values());
    timer = setTimeout(expire, Math.max(0, first - Date.now()));
  };
  const expire = () => {
    const now = Date.now();
    for (const [n, until] of waits) if (until <= now) waits.delete(n);
    arm();
    end();
  };
  return {
    /** Counts `call`, whose answer is `answer`, if it is a pairing call that waits: its `later` event comes after its answer, as the worker sends them in order. */
    note(call: string, answer: Promise<Uint8Array>) {
      if (!PAIRING.has(call)) return;
      answer.then(
        (bytes) => {
          const later = (decode(bytes) as { ok?: { later?: unknown } } | null)
            ?.ok?.later;
          if (typeof later !== "number") return;
          waits.set(later, Date.now() + hold);
          arm();
        },
        () => {},
      );
    },
    /** Takes an event of the worker: a `later` event ends the call it numbers. */
    event(bytes: Uint8Array) {
      const message = decode(bytes) as { event?: string; later?: unknown };
      if (message.event !== "later" || typeof message.later !== "number") {
        return;
      }
      if (!waits.delete(message.later)) return;
      arm();
      end();
    },
    /** Whether a pairing call waits. */
    waiting: () => waits.size > 0,
    /** Forgets every call: the worker stopped. */
    clear() {
      waits.clear();
      arm();
    },
  };
};
