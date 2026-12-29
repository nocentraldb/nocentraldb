// The types of accounts in the TypeScript SDK (NOC-316; RFC 0009,
// "Accounts and devices"; the shapes the owner decided on NOC-321,
// Carsten, 2026-11-15). What makes them is in accountCalls.ts, but for
// `nc.pairingAnswer`, which reads an answer's text as `nc.invitation` reads
// an invitation's.

import { NcError } from "./error.ts";
import * as texts from "./texts.ts";

type Id = string;

/** The account's recovery code, held until the person stored it (RFC 0010, "The recovery code"). Its string, JSON and inspect forms are `"RecoveryCode(redacted)"`. */
export interface RecoveryCode {
  /** The twelve words, for the person to write down or keep in a password manager. */
  words(): readonly string[];
  /** The two positions, counted from 1 and in order, whose words the person types back to `confirm`. The SDK picked them at random when it handed out the code: they stay the same for this object, and the next `recoveryCode()` picks new ones. */
  challenge(): readonly [number, number];
  /** The person stored the code: `answers` are the words they typed back at the positions of `challenge()`, in that order; letter case and spacing do not matter. When both match, the database forgets the code, and `recoveryCode()` answers `null` from then on. A word that does not match fails with `invalidValue`, naming its position, never a word, and the code stays. */
  confirm(answers: readonly [string, string]): Promise<void>;
}

/** A pairing answer (RFC 0010, "The pairing answer"): public data with a text form, as an invitation is. It carries the account key sealed to the one device that asked, which only that device opens. */
export interface PairingAnswer {
  /** Its text, `ncdb-pair-1:` and unpadded base64url, to show the new device as a QR code or text. */
  toString(): string;
}

const PREFIX = "ncdb-pair-1:";
/** Unpadded base64url: its alphabet, and a length no group of 4 leaves 1 character over. */
const BASE64URL = /^[A-Za-z0-9_-]+$/;

/** A pairing answer the SDK holds as its text. */
class PairingAnswerText implements PairingAnswer {
  readonly #text: string;
  constructor(text: string) {
    this.#text = text;
  }
  toString(): string {
    return this.#text;
  }
  toJSON(): string {
    return this.#text;
  }
}

/** Reads a pairing answer's text, as the new device received it (NOC-321 point 3). It checks only the prefix and the encoding, and fails with `invalidValue` otherwise; `completePairing` checks the rest. */
export const pairingAnswer = (text: string): PairingAnswer => {
  const trimmed = text.trim();
  const body = trimmed.startsWith(PREFIX)
    ? trimmed.slice(PREFIX.length)
    : undefined;
  if (body === undefined || !BASE64URL.test(body) || body.length % 4 === 1) {
    throw new NcError("invalidValue", texts.NOT_APAIRING_ANSWER);
  }
  return new PairingAnswerText(trimmed);
};

/** A pairing request this database posted through the relay, from `db.account.requestPairing` (RFC 0019, "In the SDK"). Once a device of the account challenged it, the app shows the two words of `challenged`, and nothing else of the fingerprint, for the person to type them into that device. */
export interface PairingRequest {
  /** Resolves once a device of the account challenged the request: the two positions it drew, counted from 1 and in increasing order, and this database's fingerprint words at them, the only words the app shows. It resolves the same way after a reconnect, and rejects as `completed` does when the request closes unchallenged. */
  readonly challenged: Promise<{
    readonly positions: readonly [number, number];
    readonly words: readonly [string, string];
  }>;
  /** When the request lapses, by the relay's clock: 10 minutes after the relay accepted it. */
  readonly until: Date;
  /** Resolves once a device of the account answered and the pairing completed, with the notices `completePairing` gives. Rejects with `pairingDeclined` when a device of the account declined, `pairingExpired` when the request lapsed or was withdrawn, and `invalidCertificate` for an answer of another account than the one asked. In a browser, after another tab took the database over, it resolves with no notices when the database is now paired to that account, and rejects with `pairingExpired`, reason `"lapsed"`, otherwise. */
  readonly completed: Promise<{
    readonly notices: readonly import("./members.ts").Notice[];
  }>;
  /** Withdraws the request: the relay deletes it, and `completed` rejects with `pairingExpired`. */
  withdraw(): Promise<void>;
}

/** This database's wait for an answer through the relay, from `db.account.waitForPairing`, after a device of the account scanned its invitation (RFC 0019, "One scan, the answer through the mailbox"). The app shows the invitation of `db.invitation()` as a QR code beside it. */
export interface PairingWait {
  /** When the wait lapses, by the relay's clock: 10 minutes after the relay accepted it. */
  readonly until: Date;
  /** Resolves once a device of the account sent the answer and the pairing completed, with the notices `completePairing` gives. Rejects with `pairingExpired` when the wait lapsed or was withdrawn, and `invalidCertificate` for an answer of another account than the one the app named. In a browser, after another tab took the database over, it resolves with no notices when the database is now paired to that account, and rejects with `pairingExpired`, reason `"lapsed"`, otherwise. */
  readonly completed: Promise<{
    readonly notices: readonly import("./members.ts").Notice[];
  }>;
  /** Withdraws the wait: the relay deletes it, and `completed` rejects with `pairingExpired`. */
  withdraw(): Promise<void>;
}

/** An open pairing request, as a device of the account shows it while the app follows `db.account.pairingRequests()` (RFC 0019, "In the SDK"). */
export interface IncomingPairing {
  /** Whether a person's device or an agent asks. */
  readonly kind: "device" | "agent";
  /** The id of the member that asks, 64 lowercase hex digits: the member the relay named as the request's sender. The device listed the request only after checking that its invitation derives the same id. It is the id `members.list()` shows once the member is added, which `members.remove` takes, and what `db.member` gives on the new member's own database (NOC-983). */
  readonly memberId: string;
  /** When the relay accepted the request, by its clock. */
  readonly postedAt: Date;
  /** When the request lapses, by the relay's clock. */
  readonly until: Date;
  /** Draws two different positions of the new device's fingerprint words, from 1 to 32, sends them to the relay for this request, and resolves with them, in increasing order, once the relay took them. The device keeps the invitation it holds for this request and the positions until the request closes, also across a restart. The app need not show the positions: the new device shows the words in their order. Rejects with `notAllowed` when the request has positions already, another device's or this one's, and with `pairingExpired` when it is no longer open. In a browser, another tab that takes the database over while it waits for the relay ends it with `unavailable`, and it is not sent again: the app reads the followed `pairingRequests()` again before it challenges again. */
  challenge(): Promise<readonly [number, number]>;
  /** Pairs the new device with the two words the person typed from its screen, in the order it shows them; letter case and spacing do not matter. When both match its fingerprint words at the positions this device drew, the SDK sends it the answer through the relay first, adds it as `pair` does once the relay took the answer, and gives the spaces it added it to and those whose admins the app asks; when the relay refuses the answer, it declines the request, adds nothing and rejects with `pairingDeclined`. An add that fails is tried again inside the call; one that still fails rejects the call, and the SDK tries the add again by itself on the next open of the database and the next connection to the relay, until it succeeds. For a request of kind `"agent"`, `spaces` names the spaces it joins, each with its role, as `db.account.pair` takes and checks them once the words matched and before the answer is sent; a refused space leaves the request open, and `added` lists one `agentAdded` notice per space. Rejects with `notAllowed` before `challenge()` resolved. A word that does not match rejects with `invalidValue`, naming the first or the second word, never a word, with the error's `position` (1 or 2) and `triesLeft` (2, then 1), and the request stays open, up to three pairs of words: the third pair that does not match declines the request and rejects with `pairingDeclined`. A request no longer open rejects with `pairingExpired`. In a browser, another tab that takes the database over while it waits for the relay ends it with `unavailable`, and it is not sent again: the app reads the followed `pairingRequests()` again before it tries again. */
  accept(
    answers: readonly [string, string],
    options?: {
      /** For a request of kind `"agent"`, the spaces it joins, as `db.account.pair` takes them. */
      readonly spaces?: readonly {
        readonly space: Id;
        readonly role?: "reader" | "writer" | "admin";
      }[];
    },
  ): Promise<{
    readonly added: readonly {
      readonly space: string;
      readonly notice: import("./members.ts").Notice;
    }[];
    readonly askAdmins: readonly string[];
  }>;
  /** Declines the request: the new device's `completed` rejects with `pairingDeclined`, and the account's other devices stop showing it. A follower may decline a request nobody challenged; once one is challenged, only the device that challenged it declines it. A request no longer open fails with `pairingExpired`. */
  decline(): Promise<void>;
}
