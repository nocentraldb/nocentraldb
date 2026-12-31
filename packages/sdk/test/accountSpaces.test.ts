// The account's spaces in the TypeScript SDK (NOC-1048; RFC 0010, "The
// account space"): `db.account.spaces()` gives `current()`, the core's
// `account.spaces`, and `subscribe`, which asks the core's
// `account.followSpaces` once and keeps the list current from its
// `accountSpaces` events (crates/nocentraldb/src/bridge/account.rs).
// Against a fake core.
import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
const relay = "ws://127.0.0.1:7700";
const FIRST = "0123456789abcdef0123456789abcdef";
const SECOND = "fedcba9876543210fedcba9876543210";

type List = {
  readonly spaces: readonly { readonly id: string; readonly held: boolean }[];
  readonly caughtUp: boolean;
};

/** The account's spaces, the two spaces recorded with `held` as given. */
const listOf = (first: boolean, second: boolean, caughtUp: boolean): List => ({
  spaces: [
    { id: FIRST, held: first },
    { id: SECOND, held: second },
  ],
  caughtUp,
});

const NONE: List = { spaces: [], caughtUp: false };

/** A fake core whose account's spaces are `list()`, and whose `send` raises a core event. */
const fake = (list: () => List, failFollows = 0) => {
  let failing = failFollows;
  let listener: ((event: Uint8Array) => void) | undefined;
  const calls: string[] = [];
  const core: Core = {
    call: async (bytes) => {
      const { id, call } = decode(bytes) as { id: number; call: string };
      calls.push(call);
      if (call === "open") {
        return encode({
          id,
          ok: { sync: { connection: "connected" }, identity: "ab".repeat(32) },
        });
      }
      if (call === "account.followSpaces" && failing > 0) {
        failing -= 1;
        return encode({
          id,
          error: { code: "storageFailed", message: "the follow failed" },
        });
      }
      if (call === "account.spaces" || call === "account.followSpaces") {
        return encode({ id, ok: list() });
      }
      return encode({ id, ok: null });
    },
    terminate: () => {},
    listen: (given) => {
      listener = given;
    },
  };
  const send = (event: Record<string, unknown>) => listener?.(encode(event));
  return { core, calls, send };
};

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

test("a new device of an account with two app spaces lists both", async () => {
  const { core, calls } = fake(() => listOf(true, true, true));
  const db = await connect(core, { model, lock, relay });

  const now = await db.account.spaces().current();

  expectTypeOf(now).toEqualTypeOf<{
    readonly spaces: readonly {
      readonly id: string;
      readonly held: boolean;
    }[];
    readonly caughtUp: boolean;
  }>();
  expect(now).toEqual(listOf(true, true, true));
  expect(calls).toContain("account.spaces");
});

test("held turns true as each space arrives", async () => {
  const { core, calls, send } = fake(() => listOf(false, false, true));
  const db = await connect(core, { model, lock, relay });
  const heard: List[] = [];

  const stop = db.account.spaces().subscribe((list) => heard.push(list));
  await tick();
  send({ event: "accountSpaces", spaces: listOf(true, false, true) });
  send({ event: "accountSpaces", spaces: listOf(true, true, true) });

  expect(heard).toEqual([
    listOf(false, false, true),
    listOf(true, false, true),
    listOf(true, true, true),
  ]);
  expect(calls.filter((c) => c === "account.followSpaces")).toHaveLength(1);
  stop();
});

test("a follow that failed is asked again by the next subscribe (NOC-1102)", async () => {
  const { core, calls } = fake(() => listOf(true, true, true), 1);
  const db = await connect(core, { model, lock, relay });
  const first: List[] = [];
  db.account.spaces().subscribe((list) => first.push(list));
  await tick();
  const second: List[] = [];
  db.account.spaces().subscribe((list) => second.push(list));
  await tick();
  expect(calls.filter((c) => c === "account.followSpaces")).toHaveLength(2);
  expect(first).toEqual([listOf(true, true, true)]);
  expect(second).toEqual([listOf(true, true, true)]);
});

test("after a follow that failed, a takeover follows again for the listeners (NOC-1102)", async () => {
  const { core, calls, send } = fake(() => listOf(true, true, true), 1);
  const db = await connect(core, { model, lock, relay });
  const heard: List[] = [];
  db.account.spaces().subscribe((list) => heard.push(list));
  await tick();
  expect(heard).toEqual([]);
  send({ event: "reopened", sync: { connection: "connected" } });
  await tick();
  expect(calls.filter((c) => c === "account.followSpaces")).toHaveLength(2);
  expect(heard).toEqual([listOf(true, true, true)]);
});

test("caughtUp turns true once the account space has caught up", async () => {
  const { core, send } = fake(() => NONE);
  const db = await connect(core, { model, lock, relay });
  const heard: List[] = [];
  db.account.spaces().subscribe((list) => heard.push(list));
  await tick();
  expect(heard).toEqual([NONE]);

  send({ event: "accountSpaces", spaces: listOf(false, false, false) });
  send({ event: "accountSpaces", spaces: listOf(true, true, true) });

  expect(heard.map((list) => list.caughtUp)).toEqual([false, false, true]);
});

test("a later subscriber gets the newest list at once, and a stopped one hears nothing more", async () => {
  const { core, calls, send } = fake(() => listOf(false, false, true));
  const db = await connect(core, { model, lock, relay });
  const first: List[] = [];
  const stop = db.account.spaces().subscribe((list) => first.push(list));
  await tick();
  send({ event: "accountSpaces", spaces: listOf(true, false, true) });

  const later: List[] = [];
  db.account.spaces().subscribe((list) => later.push(list));
  stop();
  send({ event: "accountSpaces", spaces: listOf(true, true, true) });

  expect(later).toEqual([listOf(true, false, true), listOf(true, true, true)]);
  expect(first).toEqual([
    listOf(false, false, true),
    listOf(true, false, true),
  ]);
  expect(calls.filter((c) => c === "account.followSpaces")).toHaveLength(1);
});

test("a takeover that finds the same list does not call the subscribers again, a new list does (NOC-1063)", async () => {
  let list = listOf(true, false, true);
  const { core, calls, send } = fake(() => list);
  const db = await connect(core, { model, lock, relay });
  const seen: List[] = [];
  db.account.spaces().subscribe((given) => seen.push(given));
  await tick();
  send({ event: "reopened", sync: { connection: "none" } });
  await tick();
  expect(calls.filter((c) => c === "account.followSpaces")).toHaveLength(2);
  expect(seen).toEqual([listOf(true, false, true)]);
  list = listOf(true, true, true);
  send({ event: "reopened", sync: { connection: "none" } });
  await tick();
  expect(seen).toEqual([listOf(true, false, true), listOf(true, true, true)]);
});
