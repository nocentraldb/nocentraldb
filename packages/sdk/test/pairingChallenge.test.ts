// The challenge of a pairing without a scan in the TypeScript SDK (RFC
// 0019, "The challenge" and "In the SDK"; pm, 2026-12-13, NOC-934): on the
// account's device `await request.challenge()` draws and sends two
// positions, and `accept(answers)` takes the two words the person typed,
// in the order the new device shows them; on the new device
// `request.challenged` resolves with the positions and its two words.
// Neither request object gives the fingerprint or its words. Against a
// fake core, whose later calls answer as `later` events
// (crates/nocentraldb/src/bridge/pairing.rs).
import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { type IncomingPairing, nc, type PairingRequest } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
const relay = "ws://127.0.0.1:7700";
const IDENTITY = "ab".repeat(32);
const UNTIL = 1_800_000_000_000;
const POSTED = UNTIL - 600_000;
const REQUEST_ID = "0f".repeat(16);
const MEMBER = "cd".repeat(32);

type Call = { call: string; args: Record<string, unknown> };

const LATER = new Set([
  "account.requestPairing",
  "account.pairingChallenged",
  "account.pairingCompleted",
  "account.challengePairing",
  "account.acceptPairing",
  "account.declinePairing",
]);

/** A fake core whose later calls answer what `results` gives for them, once `finish` runs. */
const fake = (results: Record<string, { ok?: unknown; error?: unknown }>) => {
  let listener: ((event: Uint8Array) => void) | undefined;
  const calls: Call[] = [];
  const waiting: { n: number; call: string }[] = [];
  let next = 0;
  const core: Core = {
    call: async (bytes) => {
      const { id, call, args } = decode(bytes) as {
        id: number;
        call: string;
        args: Record<string, unknown>;
      };
      calls.push({ call, args });
      if (call === "open") {
        return encode({
          id,
          ok: { sync: { connection: "connected" }, identity: IDENTITY },
        });
      }
      if (LATER.has(call)) {
        next += 1;
        waiting.push({ n: next, call });
        return encode({ id, ok: { later: next } });
      }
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
  const finish = (call: string) => {
    for (const { n } of waiting.filter((w) => w.call === call)) {
      send({ event: "later", later: n, ...results[call] });
    }
    for (let i = waiting.length - 1; i >= 0; i--) {
      if (waiting[i]?.call === call) waiting.splice(i, 1);
    }
  };
  return { core, calls, send, finish };
};

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

const SHOWN = {
  request: REQUEST_ID,
  kind: "device",
  member: MEMBER,
  postedAt: POSTED,
  until: UNTIL,
};

test("the new device's request gives no fingerprint, and challenged resolves with the positions and the two words", async () => {
  const { core, calls, finish } = fake({
    "account.requestPairing": { ok: { request: 1, until: UNTIL } },
    "account.pairingChallenged": {
      ok: { positions: [3, 17], words: ["absurd", "Atlantic"] },
    },
  });
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.requestPairing({ identity: IDENTITY });
  await tick();
  finish("account.requestPairing");
  const request = await asked;
  expectTypeOf(request).toEqualTypeOf<PairingRequest>();
  expect("fingerprint" in request).toBe(false);
  expect("fingerprintWords" in request).toBe(false);
  expectTypeOf(request.challenged).toEqualTypeOf<
    Promise<{
      readonly positions: readonly [number, number];
      readonly words: readonly [string, string];
    }>
  >();
  await tick();
  finish("account.pairingChallenged");
  expect(await request.challenged).toEqual({
    positions: [3, 17],
    words: ["absurd", "Atlantic"],
  });
  expect(
    calls.find((c) => c.call === "account.pairingChallenged")?.args,
  ).toEqual({ request: 1 });
  request.completed.catch(() => {});
});

test("challenged rejects as completed does when the request closes unchallenged", async () => {
  const { core, finish } = fake({
    "account.requestPairing": { ok: { request: 1, until: UNTIL } },
    "account.pairingChallenged": {
      error: { code: "pairingDeclined", message: "declined" },
    },
  });
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.requestPairing({ identity: IDENTITY });
  await tick();
  finish("account.requestPairing");
  const request = await asked;
  request.completed.catch(() => {});
  await tick();
  finish("account.pairingChallenged");
  await expect(request.challenged).rejects.toMatchObject({
    code: "pairingDeclined",
  });
});

test("an incoming request gives no fingerprint, challenge() sends the positions and accept the two typed words", async () => {
  const added = [
    {
      space: "aa".repeat(16),
      notice: { code: "devicePaired", text: "This device is paired." },
    },
  ];
  const { core, calls, send, finish } = fake({
    "account.challengePairing": { ok: { positions: [3, 17] } },
    "account.acceptPairing": { ok: { added, askAdmins: [] } },
  });
  const db = await connect(core, { model, lock, relay });
  const stop = db.account.pairingRequests().subscribe(() => {});
  await tick();
  send({ event: "pairingRequests", requests: [SHOWN] });
  const [request] = db.account.pairingRequests().current() as [IncomingPairing];
  expect(request.memberId).toBe(MEMBER);
  expect("fingerprint" in request).toBe(false);
  expect("fingerprintWords" in request).toBe(false);
  expectTypeOf(request.challenge).returns.toEqualTypeOf<
    Promise<readonly [number, number]>
  >();

  const challenged = request.challenge();
  await tick();
  finish("account.challengePairing");
  expect(await challenged).toEqual([3, 17]);
  expect(
    calls.find((c) => c.call === "account.challengePairing")?.args,
  ).toEqual({ request: REQUEST_ID });

  const accepted = request.accept(["absurd", "Atlantic"]);
  await tick();
  finish("account.acceptPairing");
  expect(await accepted).toEqual({ added, askAdmins: [] });
  expect(calls.find((c) => c.call === "account.acceptPairing")?.args).toEqual({
    request: REQUEST_ID,
    answers: ["absurd", "Atlantic"],
  });
  stop();
});

test("challenge() and accept reject with the core's codes", async () => {
  const { core, send, finish } = fake({
    "account.challengePairing": {
      error: { code: "notAllowed", message: "challenged already" },
    },
    "account.acceptPairing": {
      error: { code: "pairingDeclined", message: "third pair" },
    },
  });
  const db = await connect(core, { model, lock, relay });
  const stop = db.account.pairingRequests().subscribe(() => {});
  await tick();
  send({ event: "pairingRequests", requests: [SHOWN] });
  const [request] = db.account.pairingRequests().current() as [IncomingPairing];
  const challenged = request.challenge();
  await tick();
  finish("account.challengePairing");
  await expect(challenged).rejects.toMatchObject({ code: "notAllowed" });
  const accepted = request.accept(["one", "two"]);
  await tick();
  finish("account.acceptPairing");
  await expect(accepted).rejects.toMatchObject({ code: "pairingDeclined" });
  stop();
});
