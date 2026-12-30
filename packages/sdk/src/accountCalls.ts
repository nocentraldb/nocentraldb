// The account calls of the TypeScript SDK (NOC-316; RFC 0009, "Accounts and
// devices"; the shapes the owner decided on NOC-321, Carsten, 2026-11-15).
// Internal: the package's entry does not reach it.

import {
  type PairingAnswer,
  pairingAnswer,
  type RecoveryCode,
} from "./account.ts";
import { accountSpacesOf } from "./accountSpaces.ts";
import type { Cbor } from "./cbor.ts";
import { NcError } from "./error.ts";
import type { Invitation, Notice } from "./members.ts";
import { pairingOf, spacesArg } from "./pairingCalls.ts";
import * as texts from "./texts.ts";

type Ask = (call: string, args: Record<string, unknown>) => Promise<Cbor>;

const REDACTED = "RecoveryCode(redacted)";

/** The `identity` of an answer of `open` or `account.completePairing`: the recovery key in hex, or null. */
const identityOf = (answer: unknown): string | null => {
  const identity = (answer as { identity?: unknown } | null)?.identity;
  return typeof identity === "string" ? identity : null;
};

/** How a database came to its account (NOC-586). */
type Origin = "created" | "paired" | "recovered";
const ORIGINS: readonly unknown[] = ["created", "paired", "recovered"];

/** The `origin` of an answer of `open` or `account.completePairing`, or null for none, or one this SDK does not know. */
const originOf = (answer: unknown): Origin | null => {
  const origin = (answer as { origin?: unknown } | null)?.origin;
  return ORIGINS.includes(origin) ? (origin as Origin) : null;
};

/** A recovery code whose words only `words()` gives: its string, JSON and Node's inspect forms are redacted (RFC 0009). `challenge` holds the two positions the core picked (NOC-502). */
const recoveryCodeOf = (
  words: readonly string[],
  challenge: readonly [number, number],
  ask: Ask,
): RecoveryCode => {
  const kept = Object.freeze([...words]);
  const asked = Object.freeze([...challenge]) as readonly [number, number];
  const code = {
    words: () => kept,
    challenge: () => asked,
    confirm: async (answers: readonly [string, string]) => {
      await ask("account.confirmRecoveryCode", {
        answers: asked.map((position, i) => ({
          position,
          word: answers[i],
        })),
      });
    },
    toString: () => REDACTED,
    toJSON: () => REDACTED,
    [Symbol.toPrimitive]: () => REDACTED,
    [Symbol.for("nodejs.util.inspect.custom")]: () => REDACTED,
  };
  return Object.freeze(code);
};

/** The handler of each account's events, the pairing calls' (NOC-732) and its spaces' (NOC-1048), which `accountEvent` reaches. */
const events = new WeakMap<object, (message: { event?: string }) => boolean>();

/** What each account does once another tab took the database over (NOC-177). */
const reopens = new WeakMap<object, (message: object) => void>();

/** Hands `message` to the calls of `account`; whether it was one of their events. */
export const accountEvent = (account: object, message: { event?: string }) =>
  events.get(account)?.(message) ?? false;

/** Tells `account` that another tab took the database over: its core follows nothing yet; `message` is the `reopened` event, with the account its core answered on open. */
export const accountReopened = (account: object, message: object) =>
  reopens.get(account)?.(message);

/** `db.account` for the core `ask` speaks to; `identity` and `origin` are the ones the core answered on open (RFC 0015, "In the SDK"; NOC-586). */
export const accountOf = (ask: Ask, opened: Cbor) => {
  let identity = identityOf(opened);
  let origin = originOf(opened);
  const pairing = pairingOf(ask, (completed) => {
    identity = identityOf(completed);
    origin = originOf(completed);
  });
  const accountSpaces = accountSpacesOf(ask);
  const account = {
    spaces: accountSpaces.spaces,
    requestPairing: pairing.calls.requestPairing,
    waitForPairing: pairing.calls.waitForPairing,
    pairThroughRelay: pairing.calls.pairThroughRelay,
    // A database waiting to be paired holds no account key (NOC-744).
    pairingRequests: () => {
      if (identity === null) {
        throw new NcError(
          "notAllowed",
          texts.PAIRING_REQUESTS_NEED_ACCOUNT_KEY,
        );
      }
      return pairing.calls.pairingRequests();
    },
    get identity(): string | null {
      return identity;
    },
    get origin(): Origin | null {
      return origin;
    },
    recoveryCode: async (): Promise<RecoveryCode | null> => {
      const answer = (await ask("account.recoveryCode", {})) as {
        words?: unknown;
        challenge?: unknown;
      } | null;
      return Array.isArray(answer?.words) && Array.isArray(answer?.challenge)
        ? recoveryCodeOf(
            answer.words as string[],
            answer.challenge as [number, number],
            ask,
          )
        : null;
    },
    recovered: async (): Promise<Notice | null> =>
      ((await ask("account.recovered", {})) as Notice | null) ?? null,
    pair: async ({
      kind,
      invitation,
      spaces,
    }: {
      kind: "device" | "agent";
      invitation: Invitation;
      spaces?: Parameters<typeof spacesArg>[0];
    }) => {
      const paired = (await ask("account.pair", {
        kind,
        invitation: String(invitation),
        ...spacesArg(spaces),
      })) as unknown as {
        answer: string;
        added: { space: string; notice: Notice }[];
        askAdmins: string[];
      };
      return {
        answer: pairingAnswer(paired.answer) as PairingAnswer,
        added: paired.added ?? [],
        askAdmins: paired.askAdmins ?? [],
      };
    },
    pairingFingerprint: async (invitation: Invitation): Promise<string> =>
      (await ask("account.pairingFingerprint", {
        invitation: String(invitation),
      })) as string,
    pairingFingerprintWords: async (
      invitation: Invitation,
    ): Promise<readonly string[]> =>
      (await ask("account.pairingFingerprintWords", {
        invitation: String(invitation),
      })) as readonly string[],
    fingerprint: async (): Promise<string | null> =>
      (
        (await ask("account.fingerprint", {})) as {
          fingerprint?: string;
        } | null
      )?.fingerprint ?? null,
    fingerprintWords: async (): Promise<readonly string[] | null> =>
      (
        (await ask("account.fingerprint", {})) as {
          fingerprintWords?: readonly string[];
        } | null
      )?.fingerprintWords ?? null,
    fingerprintWordsMatch: async (
      words: readonly { readonly position: number; readonly word: string }[],
    ): Promise<boolean> =>
      (await ask("account.fingerprintWordsMatch", {
        words: words.map(({ position, word }) => ({ position, word })),
      })) === true,
    completePairing: async (answer: PairingAnswer) => {
      const completed = (await ask("account.completePairing", {
        answer: String(answer),
      })) as unknown as { readonly notices: readonly Notice[] };
      identity = identityOf(completed);
      origin = originOf(completed);
      return { notices: completed.notices };
    },
    removeMember: async (member: string, { recover }: { recover: string }) =>
      (await ask("account.removeMember", {
        member,
        recover,
      })) as unknown as {
        readonly removed: readonly {
          readonly space: string;
          readonly notice: Notice;
        }[];
        readonly askAdmins: readonly string[];
        readonly notice: Notice;
      },
    sign: async (context: string, bytes: Uint8Array): Promise<Uint8Array> =>
      (await ask("account.sign", { context, bytes })) as Uint8Array,
  };
  events.set(account, (message) => {
    if (message.event !== "accountSpaces") return pairing.event(message);
    accountSpaces.changed((message as { spaces?: unknown }).spaces);
    return true;
  });
  reopens.set(account, (message) => {
    // A tab of an SDK before NOC-1070 names no account as it takes over.
    const answered =
      "identity" in message && "origin" in message
        ? { identity: identityOf(message), origin: originOf(message) }
        : undefined;
    if (answered !== undefined) {
      identity = answered.identity;
      origin = answered.origin;
    }
    accountSpaces.reopened();
    pairing.reopened(answered);
  });
  return account;
};
