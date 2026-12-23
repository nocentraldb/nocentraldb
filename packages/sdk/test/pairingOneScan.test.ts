// Pairing with one scan in the TypeScript SDK (RFC 0019, "One scan, the
// answer through the mailbox" and "In the SDK"; NOC-733): on the new
// device `db.account.waitForPairing`, a `PairingWait` with `until`,
// `completed` and `withdraw()`; on the account's device
// `db.account.pairThroughRelay({ kind, invitation })`. What waits for the
// relay answers `{later: n}` at once and its result follows as a `later`
// event (crates/nocentraldb/src/bridge/pairing.rs). Against a fake core.
import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { NcError } from "../src/error.ts";
import { nc, type PairingWait } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
const relay = "ws://127.0.0.1:7700";
const IDENTITY = "ab".repeat(32);
const UNTIL = 1_800_000_000_000;
const SPACE = "0123456789abcdef0123456789abcdef";
const PAIRED = { code: "devicePaired", text: "This device is paired." };
const ADDED = { code: "memberAdded", text: "The member was added." };

type Call = { call: string; args: Record<string, unknown> };

/** A fake core whose later calls answer what `results` gives for them, as `later` events once `finish` runs. */
const fake = (
  results: Record<string, { ok?: unknown; error?: unknown }> = {},
  opened: string | null = IDENTITY,
) => {
  let listener: ((event: Uint8Array) => void) | undefined;
  const calls: Call[] = [];
  const waiting: { n: number; call: string }[] = [];
  let next = 0;
  const later = new Set([
    "account.waitForPairing",
    "account.pairingCompleted",
    "account.withdrawPairing",
    "account.pairThroughRelay",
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
  return { core, calls, finish };
};

const WAIT = { request: 1, until: UNTIL };

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

test("waitForPairing waits for the account's answer, and completed resolves with the notices and the account's identity", async () => {
  const { core, calls, finish } = fake(
    {
      "account.waitForPairing": { ok: WAIT },
      "account.pairingCompleted": {
        ok: { notices: [PAIRED], identity: IDENTITY, origin: "paired" },
      },
    },
    null,
  );
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.waitForPairing({ identity: IDENTITY });
  await tick();
  finish("account.waitForPairing");
  const wait = await asked;
  expectTypeOf(wait).toEqualTypeOf<PairingWait>();
  expect(wait.until).toEqual(new Date(UNTIL));
  expect(calls.find((c) => c.call === "account.waitForPairing")?.args).toEqual({
    identity: IDENTITY,
  });
  expect(
    calls.find((c) => c.call === "account.pairingCompleted")?.args,
  ).toEqual({ request: 1 });
  await tick();
  expect(db.account.identity).toBe(null);
  finish("account.pairingCompleted");
  expect(await wait.completed).toEqual({ notices: [PAIRED] });
  expect(db.account.identity).toBe(IDENTITY);
  expect(db.account.origin).toBe("paired");
});

test("withdraw ends the wait, and completed rejects with pairingExpired", async () => {
  const { core, calls, finish } = fake(
    {
      "account.waitForPairing": { ok: WAIT },
      "account.withdrawPairing": { ok: null },
      "account.pairingCompleted": {
        error: { code: "pairingExpired", message: "The wait lapsed." },
      },
    },
    null,
  );
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.waitForPairing({ identity: IDENTITY });
  await tick();
  finish("account.waitForPairing");
  const wait = await asked;
  const withdrawn = wait.withdraw();
  await tick();
  finish("account.withdrawPairing");
  await withdrawn;
  expect(calls.find((c) => c.call === "account.withdrawPairing")?.args).toEqual(
    { request: 1 },
  );
  finish("account.pairingCompleted");
  const failed = await wait.completed.catch((e: unknown) => e);
  expect(failed).toBeInstanceOf(NcError);
  expect((failed as NcError).code).toBe("pairingExpired");
});

test("waitForPairing rejects with the core's code", async () => {
  const { core, finish } = fake(
    {
      "account.waitForPairing": {
        error: { code: "unknownMailbox", message: "No mailbox." },
      },
    },
    null,
  );
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.waitForPairing({ identity: IDENTITY });
  await tick();
  finish("account.waitForPairing");
  const failed = await asked.catch((e: unknown) => e);
  expect((failed as NcError).code).toBe("unknownMailbox");
});

test("pairThroughRelay sends the kind and the scanned invitation's text, and gives the spaces added and the admins to ask", async () => {
  const { core, calls, finish } = fake({
    "account.pairThroughRelay": {
      ok: { added: [{ space: SPACE, notice: ADDED }], askAdmins: [] },
    },
  });
  const db = await connect(core, { model, lock, relay });
  const invitation = nc.invitation("ncdb-invite-1:AAECAwQ");
  const sent = db.account.pairThroughRelay({ kind: "device", invitation });
  await tick();
  finish("account.pairThroughRelay");
  expect(await sent).toEqual({
    added: [{ space: SPACE, notice: ADDED }],
    askAdmins: [],
  });
  expect(
    calls.find((c) => c.call === "account.pairThroughRelay")?.args,
  ).toEqual({ kind: "device", invitation: "ncdb-invite-1:AAECAwQ" });
});

test("pairThroughRelay sends the spaces chosen for an agent, each with its role", async () => {
  const { core, calls, finish } = fake({
    "account.pairThroughRelay": {
      ok: { added: [{ space: SPACE, notice: ADDED }], askAdmins: [] },
    },
  });
  const db = await connect(core, { model, lock, relay });
  const invitation = nc.invitation("ncdb-invite-1:AAECAwQ");
  const sent = db.account.pairThroughRelay({
    kind: "agent",
    invitation,
    spaces: [{ space: SPACE, role: "admin" }],
  });
  await tick();
  finish("account.pairThroughRelay");
  await sent;
  expect(
    calls.find((c) => c.call === "account.pairThroughRelay")?.args,
  ).toEqual({
    kind: "agent",
    invitation: "ncdb-invite-1:AAECAwQ",
    spaces: [{ space: SPACE, role: "admin" }],
  });
});

test("pairThroughRelay rejects with pairingExpired when the new device no longer waits", async () => {
  const { core, finish } = fake({
    "account.pairThroughRelay": {
      error: { code: "pairingExpired", message: "It no longer waits." },
    },
  });
  const db = await connect(core, { model, lock, relay });
  const invitation = nc.invitation("ncdb-invite-1:AAECAwQ");
  const sent = db.account.pairThroughRelay({ kind: "agent", invitation });
  await tick();
  finish("account.pairThroughRelay");
  const failed = await sent.catch((e: unknown) => e);
  expect(failed).toBeInstanceOf(NcError);
  expect((failed as NcError).code).toBe("pairingExpired");
});
