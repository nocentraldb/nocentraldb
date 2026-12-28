// The fields a pairing error carries beside its code (Carsten, 2026-12-23,
// NOC-1039 and NOC-1035; RFC 0019, "The challenge" and "In the SDK"): a
// wrong typed word gives `position`, the first word that does not match,
// and `triesLeft`, the pairs of words still allowed; every
// `pairingExpired` gives `reason`. They come from the core both in a
// call's answer and in a `later` event. Against a fake core.
import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { NcError } from "../src/error.ts";
import { type IncomingPairing, nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
const relay = "ws://127.0.0.1:7700";
const UNTIL = 1_800_000_000_000;
const SHOWN = {
  request: "0f".repeat(16),
  kind: "device",
  member: "cd".repeat(32),
  postedAt: UNTIL - 600_000,
  until: UNTIL,
};

/** A fake core: the later calls answer `{later: n}`, `answers` gives what the others answer, and `finish` sends a later call's result. */
const fake = (answers: Record<string, unknown> = {}) => {
  let listener: ((event: Uint8Array) => void) | undefined;
  const waiting: { n: number; call: string }[] = [];
  const later = new Set(["account.challengePairing", "account.acceptPairing"]);
  const core: Core = {
    call: async (bytes) => {
      const { id, call } = decode(bytes) as { id: number; call: string };
      if (call === "open") {
        return encode({
          id,
          ok: { sync: { connection: "connected" }, identity: "ab".repeat(32) },
        });
      }
      if (later.has(call)) {
        waiting.push({ n: waiting.length + 1, call });
        return encode({ id, ok: { later: waiting.length } });
      }
      if (call in answers) return encode({ id, ...(answers[call] as object) });
      if (call === "account.followPairingRequests") {
        return encode({ id, ok: [] });
      }
      return encode({ id, ok: null });
    },
    terminate: () => {},
    listen: (given) => {
      listener = given;
    },
  };
  const send = (event: Record<string, unknown>) => listener?.(encode(event));
  const finish = (call: string, result: Record<string, unknown>) => {
    for (const { n } of waiting.filter((w) => w.call === call)) {
      send({ event: "later", later: n, ...result });
    }
  };
  return { core, send, finish };
};

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

test("accept rejects a wrong word with its position and the tries left", async () => {
  const { core, send, finish } = fake();
  const db = await connect(core, { model, lock, relay });
  const stop = db.account.pairingRequests().subscribe(() => {});
  await tick();
  send({ event: "pairingRequests", requests: [SHOWN] });
  const [request] = db.account.pairingRequests().current() as [IncomingPairing];
  const accepted = request.accept(["wrong", "word"]);
  await tick();
  finish("account.acceptPairing", {
    error: {
      code: "invalidValue",
      message: "the first word does not match",
      position: 1,
      triesLeft: 2,
    },
  });
  const error = await accepted.catch((e: unknown) => e);
  expect(error).toBeInstanceOf(NcError);
  expect(error).toMatchObject({
    code: "invalidValue",
    position: 1,
    triesLeft: 2,
  });
  stop();
});

test("an answer's error carries the fields the core sets, and only those", async () => {
  const { core } = fake({
    "spaces.create": {
      error: { code: "invalidValue", message: "m", position: 2, triesLeft: 1 },
    },
    "spaces.list": { error: { code: "invalidValue", message: "m" } },
  });
  const db = await connect(core, { model, lock, relay });
  const withFields = await db.spaces.create().catch((e: unknown) => e);
  expect(withFields).toMatchObject({ position: 2, triesLeft: 1 });
  const without = (await db.spaces.list().catch((e: unknown) => e)) as NcError;
  expect(without).toBeInstanceOf(NcError);
  expect(without.position).toBeUndefined();
  expect(without.triesLeft).toBeUndefined();
  expect(without.reason).toBeUndefined();
});

test("accept rejects a request no longer open with pairingExpired and its reason", async () => {
  const { core, send, finish } = fake();
  const db = await connect(core, { model, lock, relay });
  const stop = db.account.pairingRequests().subscribe(() => {});
  await tick();
  send({ event: "pairingRequests", requests: [SHOWN] });
  const [request] = db.account.pairingRequests().current() as [IncomingPairing];
  for (const reason of [
    "lapsed",
    "withdrawn",
    "answered",
    "replaced",
  ] as const) {
    const accepted = request.accept(["a", "b"]);
    await tick();
    finish("account.acceptPairing", {
      error: { code: "pairingExpired", message: "closed", reason },
    });
    const error = await accepted.catch((e: unknown) => e);
    expect(error).toMatchObject({ code: "pairingExpired", reason });
  }
  stop();
});

test("pairThroughRelay rejects a device that does not wait with notWaiting", async () => {
  const { core } = fake({
    "account.pairThroughRelay": {
      error: { code: "pairingExpired", message: "m", reason: "notWaiting" },
    },
  });
  const db = await connect(core, { model, lock, relay });
  const error = (await db.account
    .pairThroughRelay({ kind: "device", invitation: "x" as never })
    .catch((e: unknown) => e)) as NcError;
  expect(error).toBeInstanceOf(NcError);
  expect(error.reason).toBe("notWaiting");
});

test("the fields' types", () => {
  expectTypeOf<NcError["position"]>().toEqualTypeOf<1 | 2 | undefined>();
  expectTypeOf<NcError["triesLeft"]>().toEqualTypeOf<number | undefined>();
  expectTypeOf<NcError["reason"]>().toEqualTypeOf<
    "lapsed" | "withdrawn" | "answered" | "notWaiting" | "replaced" | undefined
  >();
});
