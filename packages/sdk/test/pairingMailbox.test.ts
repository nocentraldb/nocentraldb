// Pairing without a scan in the TypeScript SDK (RFC 0019, "In the SDK";
// NOC-732): on the new device `db.account.requestPairing`, a
// `PairingRequest` with its `challenged`, `until`, `completed` and
// `withdraw()`; on the account's device `db.account.pairingRequests()`,
// whose requests carry `challenge()`, `accept(answers)` and `decline()`
// (pairingChallenge.test.ts covers the challenge).
// What waits for the relay answers `{later: n}` at once and its result
// follows as a `later` event (crates/nocentraldb/src/bridge/pairing.rs).
// Against a fake core.
import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { NcError } from "../src/error.ts";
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
const PAIRED = { code: "devicePaired", text: "This device is paired." };

type Call = { call: string; args: Record<string, unknown> };

/** A fake core whose later calls answer what `results` gives for them, as `later` events once `finish` runs. */
const fake = (
  results: Record<string, { ok?: unknown; error?: unknown }> = {},
  opened: string | null = IDENTITY,
  failFollows = 0,
) => {
  let failing = failFollows;
  let listener: ((event: Uint8Array) => void) | undefined;
  const calls: Call[] = [];
  const waiting: { n: number; call: string }[] = [];
  let next = 0;
  const later = new Set([
    "account.requestPairing",
    "account.pairingChallenged",
    "account.pairingCompleted",
    "account.challengePairing",
    "account.withdrawPairing",
    "account.acceptPairing",
    "account.declinePairing",
  ]);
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
          ok: { sync: { connection: "connected" }, identity: opened },
        });
      }
      if (later.has(call)) {
        next += 1;
        waiting.push({ n: next, call });
        return encode({ id, ok: { later: next } });
      }
      if (call === "account.followPairingRequests" && failing > 0) {
        failing -= 1;
        return encode({
          id,
          error: { code: "storageFailed", message: "the follow failed" },
        });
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
  /** Answers every later call waiting for `call`. */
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

const POSTED_REQUEST = { request: 1, until: UNTIL };

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

test("requestPairing posts the request and gives its until", async () => {
  const { core, calls, finish } = fake({
    "account.requestPairing": { ok: POSTED_REQUEST },
  });
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.requestPairing({ identity: IDENTITY });
  await tick();
  finish("account.requestPairing");
  const request = await asked;
  expectTypeOf(request).toEqualTypeOf<PairingRequest>();
  expect(request.until).toEqual(new Date(UNTIL));
  expect(calls.find((c) => c.call === "account.requestPairing")?.args).toEqual({
    identity: IDENTITY,
  });
  request.completed.catch(() => {});
});

test("completed resolves with the notices and the account's identity once the pairing completed", async () => {
  const { core, finish } = fake(
    {
      "account.requestPairing": { ok: POSTED_REQUEST },
      "account.pairingCompleted": {
        ok: { notices: [PAIRED], identity: IDENTITY, origin: "paired" },
      },
    },
    null,
  );
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.requestPairing({ identity: IDENTITY });
  await tick();
  finish("account.requestPairing");
  const request = await asked;
  await tick();
  expect(db.account.identity).toBe(null);
  finish("account.pairingCompleted");
  expect(await request.completed).toEqual({ notices: [PAIRED] });
  expect(db.account.identity).toBe(IDENTITY);
  expect(db.account.origin).toBe("paired");
});

test("completed rejects with pairingDeclined, and requestPairing with its code", async () => {
  const { core, finish } = fake({
    "account.requestPairing": { ok: POSTED_REQUEST },
    "account.pairingCompleted": {
      error: { code: "pairingDeclined", message: "declined" },
    },
  });
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.requestPairing({ identity: IDENTITY });
  await tick();
  finish("account.requestPairing");
  const request = await asked;
  await tick();
  finish("account.pairingCompleted");
  await expect(request.completed).rejects.toMatchObject({
    code: "pairingDeclined",
  });

  const refused = fake({
    "account.requestPairing": {
      error: { code: "unknownMailbox", message: "no mailbox" },
    },
  });
  const other = await connect(refused.core, { model, lock, relay });
  const failing = other.account.requestPairing({ identity: IDENTITY });
  await tick();
  refused.finish("account.requestPairing");
  const error = await failing.catch((e: unknown) => e);
  expect(error).toBeInstanceOf(NcError);
  expect(error).toMatchObject({ code: "unknownMailbox" });
});

test("withdraw asks the core to withdraw the request", async () => {
  const { core, calls, finish } = fake({
    "account.requestPairing": { ok: POSTED_REQUEST },
    "account.withdrawPairing": { ok: null },
  });
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.requestPairing({ identity: IDENTITY });
  await tick();
  finish("account.requestPairing");
  const request = await asked;
  request.completed.catch(() => {});
  const withdrawn = request.withdraw();
  await tick();
  finish("account.withdrawPairing");
  await withdrawn;
  expect(calls.find((c) => c.call === "account.withdrawPairing")?.args).toEqual(
    { request: 1 },
  );
});

const SHOWN = {
  request: REQUEST_ID,
  kind: "device",
  member: MEMBER,
  postedAt: POSTED,
  until: UNTIL,
};

test("pairingRequests follows the mailbox while subscribed and shows each request", async () => {
  const { core, calls, send } = fake();
  const db = await connect(core, { model, lock, relay });
  const requests = db.account.pairingRequests();
  expect(requests.current()).toEqual([]);
  const seen: (readonly IncomingPairing[])[] = [];
  const stop = requests.subscribe((list) => seen.push(list));
  await tick();
  expect(calls.some((c) => c.call === "account.followPairingRequests")).toBe(
    true,
  );
  send({ event: "pairingRequests", requests: [SHOWN] });
  const shown = requests.current();
  expect(shown).toHaveLength(1);
  const [first] = shown as [IncomingPairing];
  expect(first.kind).toBe("device");
  expect(first.memberId).toBe(MEMBER);
  expect(first.postedAt).toEqual(new Date(POSTED));
  expect(first.until).toEqual(new Date(UNTIL));
  expect(seen.at(-1)).toHaveLength(1);
  stop();
  await tick();
  expect(calls.some((c) => c.call === "account.unfollowPairingRequests")).toBe(
    true,
  );
});

test("a follow of pairingRequests that failed is asked again by the next subscribe (NOC-1102)", async () => {
  const { core, calls } = fake({}, IDENTITY, 1);
  const db = await connect(core, { model, lock, relay });
  const requests = db.account.pairingRequests();
  requests.subscribe(() => {});
  await tick();
  requests.subscribe(() => {});
  await tick();
  expect(
    calls.filter((c) => c.call === "account.followPairingRequests"),
  ).toHaveLength(2);
});

test("a request the relay sends twice leaves one entry in pairingRequests (NOC-806)", async () => {
  const { core, calls, send, finish } = fake({
    "account.declinePairing": { ok: null },
  });
  const db = await connect(core, { model, lock, relay });
  const requests = db.account.pairingRequests();
  const seen: (readonly IncomingPairing[])[] = [];
  const stop = requests.subscribe((list) => seen.push(list));
  await tick();
  send({ event: "pairingRequests", requests: [SHOWN] });
  send({ event: "pairingRequests", requests: [SHOWN] });
  expect(requests.current()).toHaveLength(1);
  expect(seen.at(-1)).toHaveLength(1);
  const [request] = requests.current() as [IncomingPairing];
  expect(request.memberId).toBe(MEMBER);
  const declined = request.decline();
  await tick();
  finish("account.declinePairing");
  await declined;
  expect(calls.find((c) => c.call === "account.declinePairing")?.args).toEqual({
    request: REQUEST_ID,
  });
  stop();
});

test("accept sends the typed words in their order and gives what pair gives", async () => {
  const added = [{ space: "aa".repeat(16), notice: PAIRED }];
  const { core, calls, send, finish } = fake({
    "account.challengePairing": { ok: { positions: [3, 17] } },
    "account.acceptPairing": { ok: { added, askAdmins: [] } },
    "account.declinePairing": { ok: null },
  });
  const db = await connect(core, { model, lock, relay });
  const stop = db.account.pairingRequests().subscribe(() => {});
  await tick();
  send({ event: "pairingRequests", requests: [SHOWN] });
  const [request] = db.account.pairingRequests().current() as [IncomingPairing];
  const challenged = request.challenge();
  await tick();
  finish("account.challengePairing");
  expect(await challenged).toEqual([3, 17]);
  const accepted = request.accept(["Word3", "Word17"]);
  await tick();
  finish("account.acceptPairing");
  expect(await accepted).toEqual({ added, askAdmins: [] });
  expect(calls.find((c) => c.call === "account.acceptPairing")?.args).toEqual({
    request: REQUEST_ID,
    answers: ["Word3", "Word17"],
  });
  const declined = request.decline();
  await tick();
  finish("account.declinePairing");
  await declined;
  expect(calls.find((c) => c.call === "account.declinePairing")?.args).toEqual({
    request: REQUEST_ID,
  });
  stop();
});

test("accept sends the spaces chosen for an agent, each with its role", async () => {
  const space = "aa".repeat(16);
  const added = [{ space, notice: { code: "agentAdded", text: "added" } }];
  const { core, calls, send, finish } = fake({
    "account.challengePairing": { ok: { positions: [3, 17] } },
    "account.acceptPairing": { ok: { added, askAdmins: [] } },
  });
  const db = await connect(core, { model, lock, relay });
  const stop = db.account.pairingRequests().subscribe(() => {});
  await tick();
  send({ event: "pairingRequests", requests: [{ ...SHOWN, kind: "agent" }] });
  const [request] = db.account.pairingRequests().current() as [IncomingPairing];
  const challenged = request.challenge();
  await tick();
  finish("account.challengePairing");
  await challenged;
  const accepted = request.accept(["Word3", "Word17"], {
    spaces: [{ space }, { space: "bb".repeat(16), role: "reader" }],
  });
  await tick();
  finish("account.acceptPairing");
  expect(await accepted).toEqual({ added, askAdmins: [] });
  expect(calls.find((c) => c.call === "account.acceptPairing")?.args).toEqual({
    request: REQUEST_ID,
    answers: ["Word3", "Word17"],
    spaces: [{ space }, { space: "bb".repeat(16), role: "reader" }],
  });
  stop();
});

test("pairingRequests on a database waiting to be paired throws notAllowed at once", async () => {
  const { core } = fake({}, null);
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  expect(() => db.account.pairingRequests()).toThrow(
    expect.objectContaining({ code: "notAllowed" }),
  );
});
