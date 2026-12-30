// How long a hidden page keeps the database for its pairing calls
// (NOC-1071), against the clock (NOC-1086): the hold's timer can fire a
// millisecond before `Date.now()` reaches the end of the hold, as Node's
// and the browsers' timers count on a clock of their own. The fired timer
// ends the hold all the same, and the page gives the database up.
import { afterEach, expect, test, vi } from "vitest";
import { encode } from "../src/cbor.ts";
import { pairingWaitsOf } from "../src/pairingHold.ts";

afterEach(() => {
  vi.restoreAllMocks();
});

const turn = () => new Promise((resolve) => setTimeout(resolve, 0));
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** A hold of `hold` ms with one pairing call that waits and never ends, and how often it ended. */
const waitingCall = async (hold: number) => {
  let ended = 0;
  const waits = pairingWaitsOf(hold, () => {
    ended += 1;
  });
  waits.note(
    "account.pairingCompleted",
    Promise.resolve(encode({ id: 1, ok: { later: 1 } })),
  );
  await turn();
  return { waits, ended: () => ended };
};

test("a hold whose timer fires before the clock reaches its end gives the database up", async () => {
  const { waits, ended } = await waitingCall(50);
  expect(waits.waiting()).toBe(true);
  waits.hidden();
  // From now on the clock reads 5 ms behind the timers, as if each timer
  // fired early.
  const real = Date.now.bind(Date);
  vi.spyOn(Date, "now").mockImplementation(() => real() - 5);
  await sleep(52);
  await turn();
  expect(waits.waiting()).toBe(false);
  expect(ended()).toBe(1);
});

test("a page shown and hidden again counts the whole hold anew after its first hold ended", async () => {
  const { waits, ended } = await waitingCall(50);
  waits.hidden();
  await sleep(80);
  expect(ended()).toBe(1);
  expect(waits.waiting()).toBe(false);

  waits.shown();
  expect(waits.waiting()).toBe(true);
  waits.hidden();
  expect(waits.waiting()).toBe(true);
  await sleep(20);
  expect(waits.waiting()).toBe(true);
  expect(ended()).toBe(1);
  await sleep(60);
  expect(waits.waiting()).toBe(false);
  expect(ended()).toBe(2);
});
