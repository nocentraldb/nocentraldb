// Pairing through the relay in the TypeScript SDK (RFC 0019, "In the
// SDK"): without a scan (NOC-732), `requestPairing` on the new device and
// `pairingRequests()` on a device of the account; with one scan (NOC-733),
// `waitForPairing` on the new device and `pairThroughRelay` on a device of
// the account. The core answers one call at a time, so what
// waits for the relay answers `{later: n}` at once and its result follows
// as the event `{event: "later", later: n, ok | error}`
// (crates/nocentraldb/src/bridge/pairing.rs). Internal: the package's
// entry does not reach it.

import type {
  IncomingPairing,
  PairingRequest,
  PairingWait,
} from "./account.ts";
import type { Cbor } from "./cbor.ts";
import { NcError } from "./error.ts";
import { type Failure, ncError } from "./failure.ts";
import type { Invitation, Notice } from "./members.ts";
import * as texts from "./texts.ts";

type Id = string;

type Ask = (call: string, args: Record<string, unknown>) => Promise<Cbor>;
type Later = { later?: number; ok?: Cbor; error?: Failure };
type Waiter = { resolve: (value: Cbor) => void; reject: (e: unknown) => void };
/** A call that waited for a result of a core that another tab replaced. */
type Lost = {
  call: string;
  args: Record<string, unknown>;
  /** The core whose handle `args` names, or the core it was asked on when it names none. */
  since: number;
  /** Whether it was asked again after an earlier takeover. */
  again: boolean;
} & Waiter;
type Added = {
  readonly added: readonly { readonly space: Id; readonly notice: Notice }[];
  readonly askAdmins: readonly Id[];
};

/** The calls that answer later, and the results the events bring; `lost` takes each call that waited for a result of a core that another tab replaced. */
const laterOf = (ask: Ask, lost: (call: Lost) => void) => {
  const waiting = new Map<number, Lost>();
  const early = new Map<number, Later>();
  // How many times another tab took the database over: a result numbered
  // by an earlier core settles no call.
  let core = 0;
  const settle = ({ resolve, reject }: Waiter, result: Later) => {
    if (result.error === undefined) return resolve(result.ok ?? null);
    reject(ncError(result.error));
  };
  return {
    /**
     * Asks `call`. `since` is the core whose handle `args` names, if any:
     * such a call is lost once that core is replaced, whenever its answer
     * comes. A call that names no handle waits under the number its answer
     * brings, from whichever core ran it: the tab that takes the database
     * over runs the calls no owner ran before it says `reopened`, so an
     * answer after `reopened` is the new core's. `again` marks a call asked
     * again after a takeover.
     */
    ask: async (
      call: string,
      args: Record<string, unknown>,
      { since, again = false }: { since?: number; again?: boolean } = {},
    ): Promise<Cbor> =>
      new Promise<Cbor>((resolve, reject) => {
        const waiter = { call, args, since: since ?? core, again, resolve };
        const lostOr = (go: () => void) =>
          since !== undefined && since !== core
            ? lost({ ...waiter, reject })
            : go();
        lostOr(() =>
          ask(call, args).then(
            (answer) =>
              lostOr(() => {
                const { later } = answer as { later: number };
                const result = early.get(later);
                early.delete(later);
                const entry = { ...waiter, since: core, reject };
                if (result === undefined) waiting.set(later, entry);
                else settle(entry, result);
              }),
            (error) => lostOr(() => reject(error)),
          ),
        );
      }),
    event: (result: Later) => {
      const n = result.later ?? 0;
      const waiter = waiting.get(n);
      waiting.delete(n);
      if (waiter === undefined) early.set(n, result);
      else settle(waiter, result);
    },
    /** The core this SDK speaks to now. */
    core: () => core,
    /** Another tab took the database over: its core numbers its calls from a start of its own. */
    reopened: () => {
      core += 1;
      const pending = [...waiting.values()];
      waiting.clear();
      early.clear();
      for (const waiter of pending) lost(waiter);
    },
  };
};

type Shown = {
  request: string;
  kind: "device" | "agent";
  member: string;
  postedAt: number;
  until: number;
};

type Pair = readonly [number, number];

/** The spaces chosen for an agent, each with its role, a role left out making it a writer (RFC 0009, "Accounts and devices"; NOC-929). */
type Spaces = readonly {
  readonly space: Id;
  readonly role?: "reader" | "writer" | "admin";
}[];

/** The `spaces` argument of a pairing call as the bridge takes it, left out when the app named none. */
export const spacesArg = (spaces: Spaces | undefined) =>
  spaces === undefined
    ? {}
    : {
        spaces: spaces.map(({ space, role }) =>
          role === undefined ? { space } : { space, role },
        ),
      };
type Challenge = {
  readonly positions: Pair;
  readonly words: readonly [string, string];
};

/** The account as a core answers it on open: its identity and origin, each null for none. */
export type Owner = { identity: Cbor; origin: Cbor };

/** The pairing calls of `db.account`, and the handler of their events; `paired` takes the answer of a completed pairing, with the account's identity and origin. */
export const pairingOf = (ask: Ask, paired: (answer: Cbor) => void) => {
  // The account the core that last took over answered; undefined when it
  // did not say, or no tab took over.
  let owner: Owner | undefined;
  // The identity each request or wait was posted for, by the core that
  // posted it and its handle there.
  const posted = new Map<string, string>();
  const key = (since: number, handle: unknown) => `${since}:${handle}`;
  /** Whether the database now belongs to `identity` and was paired to it. */
  const pairedTo = (identity: string | undefined) =>
    owner !== undefined &&
    identity !== undefined &&
    owner.identity === identity &&
    owner.origin === "paired";
  const unavailable = (text: string) => new NcError("unavailable", text);
  const expired = (reason: "lapsed" | "answered", text: string) =>
    ncError({ code: "pairingExpired", message: text, reason });
  /** Settles a call that waited for a result of the old core (NOC-1070): the new core holds none of its requests and numbers its calls from a start of its own. */
  const lost = (waiter: Lost) => {
    const { call, args, since, resolve, reject } = waiter;
    const identity = posted.get(key(since, args.request));
    switch (call) {
      // They only post: the relay lets a member's new request or wait take
      // the place of its open one, and a decline of a closed request fails.
      case "account.requestPairing":
      case "account.waitForPairing":
      case "account.declinePairing":
        // Once: a hidden tab gives the database up again as soon as the
        // core took the call, and the next takeover would lose it again.
        if (waiter.again) {
          reject(unavailable(texts.PAIRING_POST_ENDED_BY_TAKEOVER));
        } else {
          later.ask(call, args, { again: true }).then(resolve, reject);
        }
        return;
      // The old core may have stored the pairing just before it lost the
      // result: the account the new core answered says so. It keeps no
      // notices of a completed pairing.
      case "account.pairingCompleted":
        if (pairedTo(identity)) {
          resolve({ notices: [], ...owner } as unknown as Cbor);
        } else {
          reject(expired("lapsed", texts.PAIRING_LOST_BY_TAKEOVER));
        }
        return;
      case "account.pairingChallenged":
      case "account.withdrawPairing":
        reject(
          pairedTo(identity)
            ? expired("answered", texts.PAIRING_DONE_BEFORE_TAKEOVER)
            : expired("lapsed", texts.PAIRING_LOST_BY_TAKEOVER),
        );
        return;
      // They act, and must not run twice.
      case "account.pairThroughRelay":
        reject(unavailable(texts.PAIR_THROUGH_RELAY_ENDED_BY_TAKEOVER));
        return;
      default:
        reject(unavailable(texts.PAIRING_ANSWER_ENDED_BY_TAKEOVER));
    }
  };
  const later = laterOf(ask, lost);
  let shown: readonly Shown[] = [];
  const listeners = new Set<(requests: readonly IncomingPairing[]) => void>();
  // Whether the core follows the mailbox for this page; a failed follow
  // leaves it false, so the next subscribe asks again (NOC-1102).
  let following = false;
  const incoming = (raw: Shown): IncomingPairing => {
    const request = raw.request;
    return Object.freeze({
      kind: raw.kind,
      memberId: raw.member,
      postedAt: new Date(raw.postedAt),
      until: new Date(raw.until),
      challenge: async () => {
        const { positions } = (await later.ask("account.challengePairing", {
          request,
        })) as unknown as { positions: number[] };
        return Object.freeze([...positions]) as unknown as Pair;
      },
      accept: async (
        answers: readonly [string, string],
        options?: { spaces?: Spaces },
      ) =>
        (await later.ask("account.acceptPairing", {
          request,
          answers: [answers[0], answers[1]],
          ...spacesArg(options?.spaces),
        })) as unknown as Added,
      decline: async () => {
        await later.ask("account.declinePairing", { request });
      },
    });
  };
  const current = () => shown.map(incoming);
  const changed = (requests: unknown) => {
    shown = Array.isArray(requests) ? (requests as Shown[]) : [];
    for (const listener of [...listeners]) listener(current());
  };
  const follow = () => {
    following = true;
    ask("account.followPairingRequests", {}).then(changed, () => {
      following = false;
    });
  };
  /** The `completed`, `until` and `withdraw` of a request or a wait the core posted under the handle `request`. */
  const held = (
    raw: { request: number; until: number },
    identity: string,
    since: number,
  ) => {
    const handle = { request: raw.request };
    posted.set(key(since, raw.request), identity);
    const completed = later
      .ask("account.pairingCompleted", handle, { since })
      .then((answer) => {
        paired(answer);
        const { notices } = answer as unknown as { notices: Notice[] };
        return { notices } as { readonly notices: readonly Notice[] };
      });
    completed.catch(() => {});
    return {
      until: new Date(raw.until),
      completed,
      withdraw: async () => {
        await later.ask("account.withdrawPairing", handle, { since });
      },
    };
  };
  const calls = {
    requestPairing: async ({
      identity,
    }: {
      identity: string;
    }): Promise<PairingRequest> => {
      const raw = (await later.ask("account.requestPairing", {
        identity,
      })) as unknown as { request: number; until: number };
      const since = later.core();
      const challenged = later
        .ask("account.pairingChallenged", { request: raw.request }, { since })
        .then((answer) => {
          const { positions, words } = answer as unknown as {
            positions: number[];
            words: string[];
          };
          return Object.freeze({
            positions: Object.freeze([...positions]),
            words: Object.freeze([...words]),
          }) as Challenge;
        });
      challenged.catch(() => {});
      return Object.freeze({ challenged, ...held(raw, identity, since) });
    },
    waitForPairing: async ({
      identity,
    }: {
      identity: string;
    }): Promise<PairingWait> => {
      const raw = (await later.ask("account.waitForPairing", {
        identity,
      })) as unknown as { request: number; until: number };
      return Object.freeze(held(raw, identity, later.core()));
    },
    pairThroughRelay: async ({
      kind,
      invitation,
      spaces,
    }: {
      kind: "device" | "agent";
      invitation: Invitation;
      spaces?: Spaces;
    }) =>
      (await later.ask("account.pairThroughRelay", {
        kind,
        invitation: String(invitation),
        ...spacesArg(spaces),
      })) as unknown as Added,
    pairingRequests: () => ({
      current,
      subscribe: (listener: (requests: readonly IncomingPairing[]) => void) => {
        listeners.add(listener);
        if (!following) follow();
        listener(current());
        return () => {
          if (!listeners.delete(listener) || listeners.size > 0) return;
          following = false;
          shown = [];
          ask("account.unfollowPairingRequests", {}).catch(() => {});
        };
      },
    }),
  };
  /** Handles a `later` or `pairingRequests` event; whether it was one. */
  const event = (message: { event?: string }): boolean => {
    if (message.event === "later") later.event(message as Later);
    else if (message.event === "pairingRequests") {
      changed((message as { requests?: unknown }).requests);
    } else return false;
    return true;
  };
  /** Another tab took the database over; `answered` is the account its core answered, if it said. */
  const reopened = (answered: Owner | undefined) => {
    owner = answered;
    later.reopened();
    if (listeners.size > 0) follow();
  };
  return { calls, event, reopened };
};
