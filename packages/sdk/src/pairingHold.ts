// The pairing calls an owner tab's worker took and has not ended yet
// (NOC-1071). A hidden page gives the database up at once (NOC-332), but
// the request of a new device lives only in the core that posted it, so a
// pairing that waits would end each time the person switches away, such as
// to another app on a phone. While one of these calls waits, the hidden
// page keeps the database and serves the other tabs, as an owner does, and
// gives it up once the last one ended, or 10 minutes after the page was
// hidden at the latest, the time a request lives at the relay, also when
// the app asks again after each lapse; shown again, the count starts
// anew. The time is read from the clock, so a page frozen past it gives
// the database up as soon as it runs again. Other calls that wait for the relay, such as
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

/** How long a hidden page keeps the database for its pairing calls at most, counted from when it was hidden: the 10 minutes a request lives (Carsten, 2026-12-29, NOC-1071). */
export const PAIRING_HOLD = 10 * 60_000;

/** The pairing calls a worker is waiting on; `ended` runs once none of them keeps the database any longer: the last one ended, or the page has been hidden for `hold`. */
export const pairingWaitsOf = (hold: number, ended: () => void) => {
  // The numbers the worker answered the calls with that still wait.
  const waits = new Set<number>();
  // Until when the hidden page keeps the database: none while it is shown,
  // and 0 once the hold's timer fired.
  let until: number | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** Whether a pairing call keeps the database: one waits, and the page has not been hidden for `hold` yet. The time is read from the clock, so a page frozen past it gives the database up as soon as it runs again. */
  const waiting = () =>
    waits.size > 0 && (until === undefined || Date.now() < until);
  /** Runs `ended` once the page had its turn with nothing keeping the database: the call that ends lets the SDK ask the next one, such as pairingCompleted after requestPairing, in the tasks it runs at once. */
  const end = () => {
    if (waiting()) return;
    setTimeout(() => {
      if (!waiting()) ended();
    }, 0);
  };
  const stopTimer = () => {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
  };
  return {
    /** Counts `call`, whose answer is `answer`, if it is a pairing call that waits: its `later` event comes after its answer, as the worker sends them in order. */
    note(call: string, answer: Promise<Uint8Array>) {
      if (!PAIRING.has(call)) return;
      answer.then(
        (bytes) => {
          const later = (decode(bytes) as { ok?: { later?: unknown } } | null)
            ?.ok?.later;
          if (typeof later === "number") waits.add(later);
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
      end();
    },
    /** The page was hidden: from now on, the pairing calls keep the database for `hold` at most, old ones and new ones alike. */
    hidden() {
      if (until !== undefined) return;
      until = Date.now() + hold;
      stopTimer();
      timer = setTimeout(() => {
        timer = undefined;
        // The timer ends the hold, also when it fires before the clock
        // reads `until`, as timers count on a clock of their own: else
        // nothing would check again (NOC-1086).
        until = 0;
        end();
      }, hold);
    },
    /** The page was shown: a later hide counts anew. */
    shown() {
      until = undefined;
      stopTimer();
    },
    waiting,
    /** Forgets every call: the worker stopped. */
    clear() {
      waits.clear();
    },
  };
};
