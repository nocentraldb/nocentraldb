// A page keeps the worker a closed database gave back and opens the next
// database in it (NOC-698): WebKit does not fetch a worker's script from
// its cache when offline, so a new worker for each `nc.open` meant a loaded
// page could not reopen its own data without network. The browsers run it
// with the real worker in scripts/sdk-browser/offlineReopen.e2e.test.mjs.
import { expect, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type WorkerLike, workers } from "../src/workerHost.ts";

/** A worker as the page sees it, which the test answers in its place. */
class FakeWorker implements WorkerLike {
  onmessage: ((message: MessageEvent) => void) | null = null;
  onerror: ((event: ErrorEvent) => void) | null = null;
  sent: unknown[] = [];
  postMessage(message: unknown) {
    this.sent.push(message);
  }
  /** Sends the page `data`, as the worker's `postMessage` does. */
  send(data: unknown) {
    this.onmessage?.({ data } as MessageEvent);
  }
  /** Fails, as an uncaught error in the worker does. */
  fail(message: string) {
    this.onerror?.({ message } as ErrorEvent);
  }
}

/** A pool whose workers the test reaches, in the order they were started. */
const pool = () => {
  const started: FakeWorker[] = [];
  const start = workers(() => {
    const worker = new FakeWorker();
    started.push(worker);
    return worker;
  });
  return { start, started };
};

const request = (id: number) => encode({ id, call: "spaces.list", args: {} });

test("the next open runs in the worker a closed database gave back idle", async () => {
  const { start, started } = pool();
  const first = start();
  first.terminate();
  expect(started[0]?.sent).toEqual(["stop"]);
  started[0]?.send({ stopped: "idle" });
  const second = start();
  expect(started).toHaveLength(1);
  const answered = second.call(request(1));
  started[0]?.send({ answer: encode({ id: 1, ok: [] }) });
  expect(decode(await answered)).toEqual({ id: 1, ok: [] });
});

test("a worker that ended, as one whose core failed does, is not used again", () => {
  const { start, started } = pool();
  start().terminate();
  started[0]?.send({ stopped: "ended" });
  start();
  expect(started).toHaveLength(2);
});

test("a worker still in use is not given to another open", () => {
  const { start, started } = pool();
  start();
  start();
  expect(started).toHaveLength(2);
});

test("an open while the last worker is still stopping waits for it and runs in it once it is idle", async () => {
  const { start, started } = pool();
  start().terminate();
  const reopened = start();
  const answered = reopened.call(request(1));
  expect(started).toHaveLength(1);
  expect(started[0]?.sent).toEqual(["stop"]);
  started[0]?.send({ stopped: "idle" });
  expect(started).toHaveLength(1);
  expect(decode(started[0]?.sent[1] as Uint8Array)).toEqual(
    decode(request(1)),
  );
  started[0]?.send({ answer: encode({ id: 1, ok: [] }) });
  expect(decode(await answered)).toEqual({ id: 1, ok: [] });
});

test("an open while the last worker is still stopping starts a new worker once that one ended", async () => {
  const { start, started } = pool();
  start().terminate();
  const reopened = start();
  const answered = reopened.call(request(1));
  started[0]?.send({ stopped: "ended" });
  expect(started).toHaveLength(2);
  expect(decode(started[1]?.sent[0] as Uint8Array)).toEqual(
    decode(request(1)),
  );
  started[1]?.send({ answer: encode({ id: 1, ok: [] }) });
  expect(decode(await answered)).toEqual({ id: 1, ok: [] });
});

test("an idle worker that fails is not used again", () => {
  const { start, started } = pool();
  start().terminate();
  started[0]?.send({ stopped: "idle" });
  started[0]?.fail("gone");
  start();
  expect(started).toHaveLength(2);
});

test("events reach the open that holds the worker, not the one before it", () => {
  const { start, started } = pool();
  const first = start();
  const heardFirst: unknown[] = [];
  first.listen((bytes) => heardFirst.push(decode(bytes)));
  first.terminate();
  started[0]?.send({ event: encode({ event: "folded", folds: [] }) });
  started[0]?.send({ stopped: "idle" });
  const second = start();
  const heardSecond: unknown[] = [];
  second.listen((bytes) => heardSecond.push(decode(bytes)));
  started[0]?.send({ event: encode({ event: "relay", request: 1 }) });
  expect(heardFirst).toEqual([{ event: "folded", folds: [] }]);
  expect(heardSecond).toEqual([{ event: "relay", request: 1 }]);
});

test("a call after the worker was given back fails instead of reaching the next open's database", async () => {
  const { start, started } = pool();
  const first = start();
  first.terminate();
  started[0]?.send({ stopped: "idle" });
  start();
  await expect(first.call(request(1))).rejects.toMatchObject({
    code: "closed",
  });
  expect(started[0]?.sent).toEqual(["stop"]);
});

test("an open a reused worker could not run on its old storage goes to a new worker, and its answer comes from there", async () => {
  const { start, started } = pool();
  start().terminate();
  started[0]?.send({ stopped: "idle" });
  const reopened = start();
  const open = encode({ id: 1, call: "open", args: { name: "lost" } });
  const answered = reopened.call(open);
  // The worker's pool lost its directory (NOC-445): it ends and says so.
  started[0]?.send({ stale: true });
  expect(started).toHaveLength(2);
  expect(decode(started[1]?.sent[0] as Uint8Array)).toEqual({
    id: 1,
    call: "open",
    args: { name: "lost" },
  });
  started[1]?.send({ answer: encode({ id: 1, ok: {} }) });
  expect(decode(await answered)).toEqual({ id: 1, ok: {} });
});
