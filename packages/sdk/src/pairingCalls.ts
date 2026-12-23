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
import type { Invitation, Notice } from "./members.ts";

type Id = string;

type Ask = (call: string, args: Record<string, unknown>) => Promise<Cbor>;
type Failure = { code: string; message: string; ids?: string[] };
type Later = { later?: number; ok?: Cbor; error?: Failure };
type Waiter = { resolve: (value: Cbor) => void; reject: (e: unknown) => void };
type Added = {
  readonly added: readonly { readonly space: Id; readonly notice: Notice }[];
  readonly askAdmins: readonly Id[];
};

/** The calls that answer later, and the results the events bring. */
const laterOf = (ask: Ask) => {
  const waiting = new Map<number, Waiter>();
  const early = new Map<number, Later>();
  const settle = ({ resolve, reject }: Waiter, result: Later) => {
    if (result.error === undefined) return resolve(result.ok ?? null);
    const { code, message, ids } = result.error;
    reject(new NcError(code, message, ids ?? []));
  };
  return {
    ask: async (call: string, args: Record<string, unknown>) => {
      const { later } = (await ask(call, args)) as { later: number };
      return new Promise<Cbor>((resolve, reject) => {
        const result = early.get(later);
        early.delete(later);
        if (result === undefined) waiting.set(later, { resolve, reject });
        else settle({ resolve, reject }, result);
      });
    },
    event: (result: Later) => {
      const n = result.later ?? 0;
      const waiter = waiting.get(n);
      waiting.delete(n);
      if (waiter === undefined) early.set(n, result);
      else settle(waiter, result);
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
  readonly space: string;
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

/** The pairing calls of `db.account`, and the handler of their events; `paired` takes the answer of a completed pairing, with the account's identity and origin. */
export const pairingOf = (ask: Ask, paired: (answer: Cbor) => void) => {
  const later = laterOf(ask);
  let shown: readonly Shown[] = [];
  const listeners = new Set<(requests: readonly IncomingPairing[]) => void>();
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
  /** The `completed`, `until` and `withdraw` of a request or a wait the core posted under the handle `request`. */
  const held = (posted: { request: number; until: number }) => {
    const handle = { request: posted.request };
    const completed = later
      .ask("account.pairingCompleted", handle)
      .then((answer) => {
        paired(answer);
        const { notices } = answer as unknown as { notices: Notice[] };
        return { notices } as { readonly notices: readonly Notice[] };
      });
    completed.catch(() => {});
    return {
      until: new Date(posted.until),
      completed,
      withdraw: async () => {
        await later.ask("account.withdrawPairing", handle);
      },
    };
  };
  const calls = {
    requestPairing: async ({
      identity,
    }: {
      identity: string;
    }): Promise<PairingRequest> => {
      const posted = (await later.ask("account.requestPairing", {
        identity,
      })) as unknown as { request: number; until: number };
      const challenged = later
        .ask("account.pairingChallenged", { request: posted.request })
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
      return Object.freeze({ challenged, ...held(posted) });
    },
    waitForPairing: async ({
      identity,
    }: {
      identity: string;
    }): Promise<PairingWait> => {
      const posted = (await later.ask("account.waitForPairing", {
        identity,
      })) as unknown as { request: number; until: number };
      return Object.freeze(held(posted));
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
        if (listeners.size === 1) {
          ask("account.followPairingRequests", {}).then(changed, () => {});
        }
        listener(current());
        return () => {
          if (!listeners.delete(listener) || listeners.size > 0) return;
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
  return { calls, event };
};
