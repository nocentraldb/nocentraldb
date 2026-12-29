// A pairing call that waits when another tab takes the database over
// (NOC-1070). The new core counts its later calls from 1 again and holds
// none of the old core's requests, so no result of the old core may settle
// a call, and no result of the new core may settle an old call. A call
// that only posts is asked again: the relay lets a member's new request or
// wait take the place of its open one. A call that acts is not sent twice:
// it fails with `unavailable`. A request or a wait the old core held can
// no longer be followed: unless the account the new core answered shows
// that the old core stored the pairing, its `challenged`, `completed` and
// `withdraw` fail with `pairingExpired`, reason `"lapsed"`. If it did,
// `completed` resolves, with no notices, since the core keeps none, and
// `challenged` and `withdraw` fail with reason `"answered"`. A followed
// mailbox is followed again.
// Against a fake core.
import { expect, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
const relay = "ws://127.0.0.1:7700";
const IDENTITY = "ab".repeat(32);
const UNTIL = 1_800_000_000_000;
const REQUEST_ID = "0f".repeat(16);
const MEMBER = "cd".repeat(32);
const SHOWN = {
  request: REQUEST_ID,
  kind: "device",
  member: MEMBER,
  postedAt: UNTIL - 600_000,
  until: UNTIL,
};

const LATER = new Set([
  "account.requestPairing",
  "account.waitForPairing",
  "account.pairThroughRelay",
  "account.pairingChallenged",
  "account.pairingCompleted",
  "account.challengePairing",
  "account.withdrawPairing",
  "account.acceptPairing",
  "account.declinePairing",
]);

type Call = { call: string; args: Record<string, unknown> };

/** A fake core, opened with the account `opened`, whose later calls wait until `answer` runs; `takeOver` stands for another tab's core, which counts from 1 again, forgets every waiting call and names the account it opened with, when `owner` gives one. */
const fake = (opened: string | null = IDENTITY) => {
  let listener: ((event: Uint8Array) => void) | undefined;
  const calls: Call[] = [];
  let waiting: { n: number; call: string }[] = [];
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
          ok: {
            sync: { connection: "connected" },
            identity: opened,
            origin: opened === null ? null : "created",
          },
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
  /** Answers the waiting calls of `call` with `result`. */
  const answer = (call: string, result: { ok?: unknown; error?: unknown }) => {
    for (const { n } of waiting.filter((w) => w.call === call)) {
      send({ event: "later", later: n, ...result });
    }
    waiting = waiting.filter((w) => w.call !== call);
  };
  const takeOver = (owner?: {
    identity: string | null;
    origin: string | null;
  }) => {
    next = 0;
    waiting = [];
    send({ event: "reopened", sync: { connection: "none" }, ...owner });
  };
  const count = (call: string) => calls.filter((c) => c.call === call).length;
  return { core, calls, send, answer, takeOver, count };
};

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

/** What `promise` settled with after a few ticks: its value, its error, or "pending". */
const settled = async (promise: Promise<unknown>) => {
  const pending = Symbol("pending");
  const outcome = await Promise.race([
    promise.then(
      (value) => ({ value }),
      (error: unknown) => ({ error }),
    ),
    (async () => {
      for (let i = 0; i < 5; i++) await tick();
      return pending;
    })(),
  ]);
  return outcome === pending ? "pending" : outcome;
};

const posted = { ok: { request: 1, until: UNTIL } };

test("a requestPairing that waits when another tab takes over is posted again and settles with the new core's answer", async () => {
  const { core, answer, takeOver, count } = fake();
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.requestPairing({ identity: IDENTITY });
  await tick();
  takeOver();
  await tick();
  expect(count("account.requestPairing")).toBe(2);
  answer("account.requestPairing", posted);
  const request = await settled(asked);
  expect(request).toMatchObject({ value: { until: new Date(UNTIL) } });
});

test("a requestPairing posted again and lost to a second takeover fails with unavailable, and is not posted a third time", async () => {
  const { core, takeOver, count } = fake();
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.requestPairing({ identity: IDENTITY });
  asked.catch(() => {});
  await tick();
  takeOver();
  await tick();
  takeOver();
  await tick();
  expect(await settled(asked)).toMatchObject({
    error: { code: "unavailable" },
  });
  expect(count("account.requestPairing")).toBe(2);
});

test("a waitForPairing that waits when another tab takes over is posted again", async () => {
  const { core, answer, takeOver, count } = fake();
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.waitForPairing({ identity: IDENTITY });
  await tick();
  takeOver();
  await tick();
  expect(count("account.waitForPairing")).toBe(2);
  answer("account.waitForPairing", posted);
  expect(await settled(asked)).toMatchObject({
    value: { until: new Date(UNTIL) },
  });
});

const unpaired = { identity: null, origin: null };

test("the old core's request fails its challenged, completed and withdraw with pairingExpired, lapsed, and takes no result of the new core", async () => {
  const { core, answer, takeOver } = fake(null);
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.requestPairing({ identity: IDENTITY });
  await tick();
  answer("account.requestPairing", posted);
  const old = await asked;
  takeOver(unpaired);
  await tick();
  const expired = { code: "pairingExpired", reason: "lapsed" };
  expect(await settled(old.challenged)).toMatchObject({ error: expired });
  expect(await settled(old.completed)).toMatchObject({ error: expired });
  expect(await settled(old.withdraw())).toMatchObject({ error: expired });

  // The new core numbers its first later call 1, as the old core did.
  const again = db.account.requestPairing({ identity: IDENTITY });
  await tick();
  answer("account.requestPairing", posted);
  const fresh = await again;
  await tick();
  answer("account.pairingCompleted", {
    ok: { notices: [], identity: IDENTITY, origin: "paired" },
  });
  expect(await settled(fresh.completed)).toEqual({ value: { notices: [] } });
});

test("a pairing the old core stored before it lost the result resolves completed, and fails challenged and withdraw as answered", async () => {
  const { core, answer, takeOver } = fake(null);
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.requestPairing({ identity: IDENTITY });
  await tick();
  answer("account.requestPairing", posted);
  const old = await asked;
  // The old core stored the pairing; its result never reached this tab.
  takeOver({ identity: IDENTITY, origin: "paired" });
  await tick();
  expect(await settled(old.completed)).toEqual({ value: { notices: [] } });
  expect(db.account.identity).toBe(IDENTITY);
  expect(db.account.origin).toBe("paired");
  const answered = { code: "pairingExpired", reason: "answered" };
  expect(await settled(old.challenged)).toMatchObject({ error: answered });
  expect(await settled(old.withdraw())).toMatchObject({ error: answered });
});

test("a wait the old core held resolves completed once the database is paired to its account, and fails it as lapsed for another account", async () => {
  for (const [identity, outcome] of [
    [IDENTITY, { value: { notices: [] } }],
    ["ef".repeat(32), { error: { code: "pairingExpired", reason: "lapsed" } }],
  ] as const) {
    const { core, answer, takeOver } = fake(null);
    const db = await connect(core, { model, lock, relay, pairing: "request" });
    const asked = db.account.waitForPairing({ identity: IDENTITY });
    await tick();
    answer("account.waitForPairing", posted);
    const wait = await asked;
    takeOver({ identity, origin: "paired" });
    await tick();
    expect(await settled(wait.completed)).toMatchObject(outcome);
  }
});

test("a takeover by a tab that names no account fails the old core's request as lapsed", async () => {
  const { core, answer, takeOver } = fake(null);
  const db = await connect(core, { model, lock, relay, pairing: "request" });
  const asked = db.account.requestPairing({ identity: IDENTITY });
  await tick();
  answer("account.requestPairing", posted);
  const old = await asked;
  takeOver();
  await tick();
  expect(await settled(old.completed)).toMatchObject({
    error: { code: "pairingExpired", reason: "lapsed" },
  });
  expect(db.account.identity).toBe(null);
});

test("a pairThroughRelay that waits when another tab takes over fails with unavailable and is not sent again", async () => {
  const { core, takeOver, count } = fake();
  const db = await connect(core, { model, lock, relay });
  const paired = db.account.pairThroughRelay({
    kind: "device",
    invitation: "ncdb-invite-1:00" as never,
  });
  paired.catch(() => {});
  await tick();
  takeOver();
  await tick();
  expect(await settled(paired)).toMatchObject({
    error: { code: "unavailable" },
  });
  expect(count("account.pairThroughRelay")).toBe(1);
});

test("an accept and a challenge that wait when another tab takes over fail with unavailable and are not sent again, and a decline is sent again", async () => {
  const { core, send, takeOver, count } = fake();
  const db = await connect(core, { model, lock, relay });
  const requests = db.account.pairingRequests();
  requests.subscribe(() => {});
  await tick();
  send({ event: "pairingRequests", requests: [SHOWN] });
  const [shown] = requests.current();
  const challenged = shown?.challenge() as Promise<unknown>;
  const accepted = shown?.accept(["one", "two"]) as Promise<unknown>;
  const declined = shown?.decline() as Promise<unknown>;
  for (const call of [challenged, accepted, declined]) call.catch(() => {});
  await tick();
  takeOver();
  await tick();
  expect(await settled(challenged)).toMatchObject({
    error: { code: "unavailable" },
  });
  expect(await settled(accepted)).toMatchObject({
    error: { code: "unavailable" },
  });
  expect(count("account.challengePairing")).toBe(1);
  expect(count("account.acceptPairing")).toBe(1);
  expect(count("account.declinePairing")).toBe(2);
});

test("a followed mailbox is followed again after another tab takes over", async () => {
  const { core, takeOver, count } = fake();
  const db = await connect(core, { model, lock, relay });
  db.account.pairingRequests().subscribe(() => {});
  await tick();
  expect(count("account.followPairingRequests")).toBe(1);
  takeOver();
  await tick();
  expect(count("account.followPairingRequests")).toBe(2);
});
