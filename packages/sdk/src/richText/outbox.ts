// The outbox in the page: its on-device format, version 1 (RFC 0013,
// "When the page goes away: the outbox"; NOC-655). One localStorage item
// per binding that has edits the core has not answered, keyed by the
// database, the field and the client id; its value is JSON with the
// member and the binding's unanswered Yjs update in base64. Internal.

/** The parts of localStorage the outbox uses. */
export interface OutboxStorage {
  readonly length: number;
  key(index: number): string | null;
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

/** The field an entry waits for. */
export interface OutboxTarget {
  readonly space: string;
  readonly collection: string;
  readonly id: string;
  readonly field: string;
}

/** What an item of the outbox reads as. */
export type Parsed =
  | {
      readonly kind: "entry";
      readonly target: OutboxTarget;
      readonly client: number;
      readonly member: string;
      readonly update: Uint8Array;
    }
  /** A version this SDK does not know: left for a newer one. */
  | { readonly kind: "later" }
  | { readonly kind: "unreadable"; readonly target?: OutboxTarget };

const VERSION = 1;

/** The start of every key of `database`'s entries. */
export const outboxPrefix = (database: string): string =>
  `nocentraldb/${database}/rich-text-outbox/`;

/** The key of the entry of `target` under `client`, which is also its Web Lock's name. */
export const outboxKey = (
  database: string,
  { space, collection, id, field }: OutboxTarget,
  client: number,
): string =>
  `${outboxPrefix(database)}${space}/${collection}/${id}/${field}/${client}`;

const toBase64 = (bytes: Uint8Array): string => {
  let binary = "";
  for (let at = 0; at < bytes.length; at += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
  }
  return btoa(binary);
};

const fromBase64 = (text: string): Uint8Array =>
  Uint8Array.from(atob(text), (char) => char.charCodeAt(0));

/** An entry's value. */
export const encodeEntry = (member: string, update: Uint8Array): string =>
  JSON.stringify({ v: VERSION, member, update: toBase64(update) });

const HEX32 = /^[0-9a-f]{32}$/;
const NAME = /^[a-z][A-Za-z0-9]{0,62}$/;

/** The field and client id a key of `database` names, or undefined. */
const targetOf = (
  database: string,
  key: string,
): { target: OutboxTarget; client: number } | undefined => {
  const prefix = outboxPrefix(database);
  if (!key.startsWith(prefix)) return undefined;
  const parts = key.slice(prefix.length).split("/");
  if (parts.length !== 5) return undefined;
  const [space, collection, id, field, client] = parts as [
    string,
    string,
    string,
    string,
    string,
  ];
  if (!HEX32.test(space) || !HEX32.test(id)) return undefined;
  if (!NAME.test(collection) || !NAME.test(field)) return undefined;
  if (!/^(0|[1-9][0-9]{0,15})$/.test(client)) return undefined;
  const number = Number(client);
  if (!Number.isSafeInteger(number)) return undefined;
  return { target: { space, collection, id, field }, client: number };
};

/** What the item `key` of `database` with `value` reads as. */
export const parseEntry = (
  database: string,
  key: string,
  value: string,
): Parsed => {
  const named = targetOf(database, key);
  const unreadable: Parsed = named
    ? { kind: "unreadable", target: named.target }
    : { kind: "unreadable" };
  let given: unknown;
  try {
    given = JSON.parse(value);
  } catch {
    return unreadable;
  }
  if (typeof given !== "object" || given === null) return unreadable;
  const { v, member, update } = given as Record<string, unknown>;
  if (typeof v === "number" && v > VERSION) return { kind: "later" };
  if (v !== VERSION || named === undefined) return unreadable;
  if (typeof member !== "string" || typeof update !== "string") {
    return unreadable;
  }
  try {
    return { kind: "entry", ...named, member, update: fromBase64(update) };
  } catch {
    return unreadable;
  }
};

/** The keys of `database`'s entries, of `target` only when given. */
export const outboxKeys = (
  storage: OutboxStorage,
  database: string,
  target?: OutboxTarget,
): string[] => {
  const prefix = target
    ? `${outboxPrefix(database)}${target.space}/${target.collection}/${target.id}/${target.field}/`
    : outboxPrefix(database);
  const keys: string[] = [];
  for (let at = 0; at < storage.length; at += 1) {
    const key = storage.key(at);
    if (key?.startsWith(prefix)) keys.push(key);
  }
  return keys;
};
