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

/** Two different positions from 1 to 32, in order, from the platform's secure generator, as the core picks a recovery code's. */
const pick = (): readonly [number, number] => {
  const picked: number[] = [];
  const byte = new Uint8Array(1);
  while (picked.length < 2) {
    globalThis.crypto.getRandomValues(byte);
    const position = ((byte[0] ?? 0) & 0x1f) + 1;
    if (!picked.includes(position)) picked.push(position);
  }
  picked.sort((a, b) => a - b);
  return Object.freeze(picked) as unknown as readonly [number, number];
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
  fingerprint: string;
  fingerprintWords: string[];
  postedAt: number;
  until: number;
};

/** The pairing calls of `db.account`, and the handler of their events; `paired` takes the answer of a completed pairing, with the account's identity and origin. */
export const pairingOf = (ask: Ask, paired: (answer: Cbor) => void) => {
  const later = laterOf(ask);
  let shown: readonly Shown[] = [];
  const listeners = new Set<(requests: readonly IncomingPairing[]) => void>();
  const incoming = (raw: Shown): IncomingPairing => {
    const asked = pick();
    const request = raw.request;
    return Object.freeze({
      kind: raw.kind,
      memberId: raw.member,
      fingerprint: raw.fingerprint,
      fingerprintWords: Object.freeze([...raw.fingerprintWords]),
      postedAt: new Date(raw.postedAt),
      until: new Date(raw.until),
      challenge: () => asked,
      accept: async (answers: readonly [string, string]) =>
        (await later.ask("account.acceptPairing", {
          request,
          answers: asked.map((position, i) => ({
            position,
            word: answers[i],
          })),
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
      })) as unknown as Shown & { request: number };
      return Object.freeze({
        fingerprint: posted.fingerprint,
        fingerprintWords: Object.freeze([...posted.fingerprintWords]),
        ...held(posted),
      });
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
    }: {
      kind: "device" | "agent";
      invitation: Invitation;
    }) =>
      (await later.ask("account.pairThroughRelay", {
        kind,
        invitation: String(invitation),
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
