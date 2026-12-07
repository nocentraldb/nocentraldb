// `nc.verifyAccountSignature` (RFC 0009, "Accounts and devices"; RFC 0003,
// "Account signature"; NOC-862): whether bytes carry an account signature
// of the account whose identity the caller names, without a database. It
// verifies with the platform's Web Crypto, Ed25519 and SHA-256, so the SDK
// gains no runtime dependency and starts no worker. RFC 0003's vectors,
// which the Rust SDK checks too, pin that both SDKs answer the same.
// Its file name is one lowercase word: the site's API reference links each
// module by an anchor in lowercase, which a camelCase name would miss.
//
// Every field of an account signature has a fixed length but the
// statement's number, so its canonical CBOR has one layout, which this
// module reads byte by byte; any other byte, a number written longer than
// its shortest form included, answers false:
//
//   a2 01 a4 01 58 20 <recovery key> 02 58 20 <account key> 03 <number>
//         04 58 40 <statement signature> 02 58 40 <signature>

/** The context string in front of an account signature's input. */
const CONTEXT = new TextEncoder().encode("nocentraldb/account-signature");
/** The context string in front of an account key statement's map. */
const STATEMENT = new TextEncoder().encode("nocentraldb/account-key-statement");
/** The longest context, in bytes. */
const MAX_CONTEXT = 64;
/** The most bytes an account signature signs. */
const MAX_BYTES = 65_536;

const HEX = /^[0-9a-f]{64}$/;

/** Whether `context` is 1 to 64 characters from 0x21 to 0x7E. */
const contextHolds = (context: string) =>
  context.length >= 1 &&
  context.length <= MAX_CONTEXT &&
  [...context].every((c) => c.charCodeAt(0) >= 0x21 && c.charCodeAt(0) <= 0x7e);

const concat = (...parts: Uint8Array[]): Uint8Array<ArrayBuffer> => {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const part of parts) {
    out.set(part, at);
    at += part.length;
  }
  return out;
};

const equal = (a: Uint8Array, b: Uint8Array) =>
  a.length === b.length && a.every((x, i) => x === b[i]);

/** The parts of an account signature, or undefined when it is not one in its canonical layout. */
const parts = (signature: Uint8Array) => {
  const expect = (at: number, bytes: number[]) =>
    bytes.every((b, i) => signature[at + i] === b);
  if (!expect(0, [0xa2, 0x01, 0xa4, 0x01, 0x58, 0x20])) return undefined;
  if (!expect(38, [0x02, 0x58, 0x20])) return undefined;
  if (!expect(73, [0x03])) return undefined;
  // The number: at least 1, in its shortest form.
  const first = signature[74];
  if (first === undefined) return undefined;
  let size: number;
  let number: bigint;
  if (first >= 0x01 && first <= 0x17) {
    size = 1;
    number = BigInt(first);
  } else if (first >= 0x18 && first <= 0x1b) {
    const width = 1 << (first - 0x18);
    if (signature.length < 75 + width) return undefined;
    number = 0n;
    for (let i = 0; i < width; i++) {
      number = (number << 8n) | BigInt(signature[75 + i] as number);
    }
    const least = width === 1 ? 24n : 1n << BigInt(4 * width);
    if (number < least) return undefined;
    size = 1 + width;
  } else {
    return undefined;
  }
  const end = 74 + size;
  if (!expect(end, [0x04, 0x58, 0x40])) return undefined;
  if (!expect(end + 67, [0x02, 0x58, 0x40])) return undefined;
  if (signature.length !== end + 134) return undefined;
  return {
    recoveryKey: signature.slice(6, 38),
    accountKey: signature.slice(41, 73),
    // The canonical map of keys 1 to 3, which the recovery key signs.
    statement: concat(new Uint8Array([0xa3]), signature.slice(3, end)),
    statementSignature: signature.slice(end + 3, end + 67),
    signature: signature.slice(end + 70),
  };
};

const sha256 = async (data: Uint8Array<ArrayBuffer>) =>
  new Uint8Array(await crypto.subtle.digest("SHA-256", data));

/** Whether `signature` is `key`'s Ed25519 signature of `message`; false for a key Web Crypto does not take. */
const ed25519 = async (
  key: Uint8Array,
  signature: Uint8Array,
  message: Uint8Array<ArrayBuffer>,
) => {
  try {
    const imported = await crypto.subtle.importKey(
      "raw",
      concat(key),
      { name: "Ed25519" },
      false,
      ["verify"],
    );
    return await crypto.subtle.verify(
      "Ed25519",
      imported,
      concat(signature),
      message,
    );
  } catch {
    return false;
  }
};

const hex = (text: string) =>
  Uint8Array.from(text.match(/../g) ?? [], (pair) => Number.parseInt(pair, 16));

/**
 * Whether `signature` is an account signature of the account whose identity is `identity`, the 64 lowercase hex digits `db.account.identity` gives, over `bytes` under `context` (RFC 0009, "Accounts and devices"). It needs no database and never throws: an identity, a context or bytes outside their form, or a signature that does not read, answer `false`.
 *
 * It keeps no state, so it accepts any account key a statement of the identity ever named, one replaced after a device was lost included (RFC 0003, "Account signature").
 */
export const verifyAccountSignature = async (
  identity: string,
  context: string,
  bytes: Uint8Array,
  signature: Uint8Array,
): Promise<boolean> => {
  if (!HEX.test(identity) || !contextHolds(context)) return false;
  if (!(bytes instanceof Uint8Array) || bytes.length > MAX_BYTES) return false;
  if (!(signature instanceof Uint8Array)) return false;
  const read = parts(signature);
  if (read === undefined) return false;
  const recoveryKey = hex(identity);
  if (!equal(read.recoveryKey, recoveryKey)) return false;
  const stated = await ed25519(
    recoveryKey,
    read.statementSignature,
    await sha256(concat(STATEMENT, read.statement)),
  );
  if (!stated) return false;
  const length = new Uint8Array(8);
  new DataView(length.buffer).setBigUint64(0, BigInt(bytes.length));
  const input = concat(
    CONTEXT,
    recoveryKey,
    new Uint8Array([context.length]),
    new TextEncoder().encode(context),
    length,
    bytes,
  );
  return ed25519(read.accountKey, read.signature, await sha256(input));
};
