// `nc.verifyAccountSignature` refuses a small-order key itself, before it
// calls Web Crypto (NOC-937; RFC 0003, "Account signature", vector
// `small-order-keys`). Web Crypto's answer for such a key differs by
// platform: Node 22's accepts the neutral point with the signature
// (R = neutral point, S = 0) for every message, Node 24's refuses it. These
// tests stand in a Web Crypto that accepts every signature, the most a
// platform could accept, so they hold on every platform the gate runs on.
//
// The eight small-order points are derived here from the curve equation,
// not copied from the code, with every encoding the Rust SDK reads as one
// of them: both sign bits, and y + p where that is below 2^255.

import { readFileSync } from "node:fs";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { nc } from "../src/index.ts";

const P = 2n ** 255n - 19n;

const pow = (base: bigint, exponent: bigint) => {
  let result = 1n;
  let b = ((base % P) + P) % P;
  for (let e = exponent; e > 0n; e >>= 1n) {
    if (e & 1n) result = (result * b) % P;
    b = (b * b) % P;
  }
  return result;
};
const inverse = (x: bigint) => pow(x, P - 2n);
const mod = (x: bigint) => ((x % P) + P) % P;

/** A square root of `x` modulo p (p = 5 mod 8), or undefined when there is none. */
const sqrt = (x: bigint) => {
  const a = mod(x);
  let r = pow(a, (P + 3n) / 8n);
  if (mod(r * r) !== a) r = mod(r * pow(2n, (P - 1n) / 4n));
  return mod(r * r) === a ? r : undefined;
};

const D = mod(-121665n * inverse(121666n));

/**
 * The y of each small-order point of -x^2 + y^2 = 1 + d x^2 y^2: 1 (order 1),
 * -1 (order 2), 0 (order 4) and the two y with y^2 = -x^2 (order 8, whose
 * double has y = 0), from d y^4 + 2 y^2 - 1 = 0.
 */
const smallOrderYs = () => {
  const ys = [1n, P - 1n, 0n];
  const root = sqrt(1n + D);
  if (root === undefined) throw new Error("1 + d has a square root");
  for (const square of [
    mod((-1n + root) * inverse(D)),
    mod((-1n - root) * inverse(D)),
  ]) {
    const y = sqrt(square);
    if (y !== undefined) ys.push(y, P - y);
  }
  return ys;
};

const encode = (y: bigint, sign: number) => {
  const out = new Uint8Array(32);
  for (let i = 0; i < 32; i++) out[i] = Number((y >> BigInt(8 * i)) & 0xffn);
  out[31] = (out[31] as number) | (sign << 7);
  return out;
};

/** Every encoding of a small-order point: each y, and y + p below 2^255, with both sign bits. */
const SMALL_ORDER = smallOrderYs()
  .flatMap((y) => (y + P < 2n ** 255n ? [y, y + P] : [y]))
  .flatMap((y) => [encode(y, 0), encode(y, 1)]);

const hex = (bytes: Uint8Array) =>
  [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
const fromHex = (text: string) =>
  Uint8Array.from(text.match(/../g) ?? [], (pair) => Number.parseInt(pair, 16));

/** An account signature in its canonical layout, statement number 1, with any two keys. */
const signature = (recoveryKey: Uint8Array, accountKey: Uint8Array) =>
  new Uint8Array([
    0xa2,
    0x01,
    0xa4,
    0x01,
    0x58,
    0x20,
    ...recoveryKey,
    0x02,
    0x58,
    0x20,
    ...accountKey,
    0x03,
    0x01,
    0x04,
    0x58,
    0x40,
    ...new Uint8Array(64),
    0x02,
    0x58,
    0x40,
    ...new Uint8Array(64),
  ]);

const CASES = readFileSync(
  new URL(
    "../../../docs/rfc/vectors/account-signature/cases.txt",
    import.meta.url,
  ),
  "utf8",
);

/** The field `name` of the vector `name`, as cases.txt writes it. */
const vector = (name: string, field: string) => {
  const block = CASES.split("\n\n").find((b) => b.startsWith(`case ${name}\n`));
  const line = block?.split("\n").find((l) => l.startsWith(`${field} `));
  if (line === undefined) throw new Error(`${field} of ${name}`);
  return line.slice(field.length + 1);
};

/** A key that is no small-order point: the recovery key of the vector `valid`. */
const ORDINARY = fromHex(vector("valid", "identity"));
const CONTEXT = "nexflow.it/agent-login";
const BYTES = new Uint8Array([1, 2, 3]);

beforeEach(() => {
  vi.spyOn(crypto.subtle, "verify").mockResolvedValue(true);
  vi.spyOn(crypto.subtle, "importKey");
  vi.spyOn(crypto.subtle, "digest");
});

afterEach(() => {
  vi.restoreAllMocks();
});

test("the curve has 14 encodings of its 8 small-order points", () => {
  expect(smallOrderYs()).toHaveLength(5);
  expect(new Set(SMALL_ORDER.map(hex)).size).toBe(14);
  expect(ORDINARY).toHaveLength(32);
});

test("with a Web Crypto that accepts every signature, ordinary keys verify", async () => {
  expect(
    await nc.verifyAccountSignature(
      hex(ORDINARY),
      CONTEXT,
      BYTES,
      signature(ORDINARY, ORDINARY),
    ),
  ).toBe(1);
});

test.each(SMALL_ORDER.map((key) => [hex(key), key] as const))(
  "a recovery key %s, a small-order point, is refused before Web Crypto",
  async (identity, key) => {
    expect(
      await nc.verifyAccountSignature(
        identity,
        CONTEXT,
        BYTES,
        signature(key, ORDINARY),
      ),
    ).toBe(null);
    expect(crypto.subtle.importKey).not.toHaveBeenCalled();
    expect(crypto.subtle.digest).not.toHaveBeenCalled();
    expect(crypto.subtle.verify).not.toHaveBeenCalled();
  },
);

test.each(SMALL_ORDER.map((key) => [hex(key), key] as const))(
  "an account key %s, a small-order point, is refused before Web Crypto",
  async (_, key) => {
    expect(
      await nc.verifyAccountSignature(
        hex(ORDINARY),
        CONTEXT,
        BYTES,
        signature(ORDINARY, key),
      ),
    ).toBe(null);
    expect(crypto.subtle.importKey).not.toHaveBeenCalled();
    expect(crypto.subtle.digest).not.toHaveBeenCalled();
    expect(crypto.subtle.verify).not.toHaveBeenCalled();
  },
);

test("the vector small-order-keys answers null with a Web Crypto that accepts it, as Node 22's does", async () => {
  expect(
    await nc.verifyAccountSignature(
      vector("small-order-keys", "identity"),
      vector("small-order-keys", "context"),
      fromHex(vector("small-order-keys", "bytes")),
      fromHex(vector("small-order-keys", "signature")),
    ),
  ).toBe(null);
});
