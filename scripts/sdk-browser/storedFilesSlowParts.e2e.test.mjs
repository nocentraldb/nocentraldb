// A stored file's parts on a slow line in the browser (NOC-1017). A part
// goes up through XMLHttpRequest and fails only after 5 minutes without
// progress, between two of its upload events or from its last one to the
// answer, however long it takes. The proxy in front of the local relay
// sends the parts' bodies at a rate all parts share, or stops them; then
// the browser hands megabytes to the socket at once, and its events come
// far apart while bytes still move. Chromium's own throttle, in the long
// cases, limits the line before the socket instead.
//
// The short case runs in each engine. The long ones take several minutes
// each and run only with SDK_BROWSER_LONG_PARTS=1; their numbers are in
// the pull request of NOC-1017. That a part fails after the limit without
// progress, and only then, the Rust tests of the part show with a short
// limit (crates/nocentraldb/src/sync/http_browser_put_tests.rs). The local
// relay ends a request whose body sends nothing for 10 s, so a part whose
// last bytes stop for good fails there first; S3 has its own limit.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it, once per
// engine.
import assert from "node:assert/strict";
import { test } from "node:test";
import { engine } from "./engine.mjs";
import { startProxy } from "./relayProxy.mjs";
import { addAndWriteIn, relayed } from "./storedFilesRelayKit.mjs";
import { setUp } from "./storedFilesTabsKit.mjs";

setUp();

const MIB = 1024 * 1024;
// A part is 8 MiB of sealed bytes, and sealing adds a little, so a file of
// 7 MiB is one part and one of 28 MiB is four.
const ONE_PART = 7 * MIB;
const FOUR_PARTS = 28 * MIB;
const LONG = process.env.SDK_BROWSER_LONG_PARTS === "1";

/** The part uploads the proxy saw, in order. */
const partsUp = (proxy) =>
  proxy.requests.filter((r) => r.kind === "parts" && r.method === "PUT");

/** Each part upload so far: when it began and was answered, in seconds after `start`, and how many body bytes went through. */
const timeline = (proxy, start) =>
  JSON.stringify(
    partsUp(proxy).map((r) => ({
      at: Math.round((r.at - start) / 1000),
      answered: r.answeredAt ? Math.round((r.answeredAt - start) / 1000) : null,
      sent: r.sent,
    })),
  );

/** How many stored files of `space` wait for the relay on `page`. */
const waiting = (page, space) =>
  page.evaluate(async (space) => {
    const project = await window.db.spaces.get(space);
    return project.status.current().filesWaiting;
  }, space);

/** Waits up to `ms` until `check` holds; fails with what it last answered. */
const waitFor = async (check, what, ms) => {
  const start = Date.now();
  for (;;) {
    const got = await check();
    if (got === true) return Date.now() - start;
    if (Date.now() - start > ms) assert.fail(`${what}: ${got}`);
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
};

/**
 * Writes a file of `size` bytes from the first tab while every part's body
 * goes at `rate` bytes per second in all, and waits up to `ms` until the
 * relay holds it. Answers how long it took and the part uploads it made.
 */
const slowly = async (size, rate, ms, where = "proxy") => {
  const proxy = await startProxy();
  const setup = await relayed(proxy);
  try {
    const writer = setup.adders[0].page;
    if (where === "proxy") proxy.throttleParts(rate);
    else {
      // Chromium's own throttle, before the socket: the browser hands
      // bytes over only as fast as the line takes them.
      const cdp = await writer.context().newCDPSession(writer);
      await cdp.send("Network.enable");
      await cdp.send("Network.emulateNetworkConditions", {
        offline: false,
        latency: 50,
        downloadThroughput: -1,
        uploadThroughput: rate,
      });
    }
    const start = Date.now();
    await addAndWriteIn(writer, setup.space, size);
    await waitFor(
      async () =>
        (await waiting(writer, setup.space)) === 0 ||
        `waiting; parts so far: ${timeline(proxy, start)}`,
      "the relay holds the file",
      ms,
    );
    return { took: Date.now() - start, parts: partsUp(proxy).length };
  } finally {
    await setup.close();
    await proxy.close();
  }
};

/**
 * Writes a file of `size` bytes from the first tab while every part stops
 * for good after `after` bytes of its body, and answers when the first try
 * of the first part began and when the second began, up to `ms` later.
 */
const stopped = async (size, after, ms) => {
  const proxy = await startProxy();
  const setup = await relayed(proxy);
  try {
    proxy.stopPartsAfter(after);
    await addAndWriteIn(setup.adders[0].page, setup.space, size);
    await waitFor(
      () => partsUp(proxy).length >= 2 || `${partsUp(proxy).length} tries`,
      "the part is tried again",
      ms,
    );
    const [first, second] = partsUp(proxy);
    return second.at - first.at;
  } finally {
    await setup.close();
    await proxy.close();
  }
};

test("a part on a slow line goes up while its bytes keep moving", async () => {
  // 100 KB/s: the browser hands about 4 MB to the socket at once, which
  // then drains for about 40 s (in Chromium on Linux).
  const { took, parts } = await slowly(ONE_PART, 100 * 1000, 4 * 60 * 1000);
  console.log(
    `one part at 100 KB/s: ${(took / 1000).toFixed(1)} s, ${parts} put(s)`,
  );
  assert.equal(parts, 1, "it went up the first time");
});

test("one part that takes longer than five minutes goes up while it keeps moving", {
  skip: !LONG,
}, async () => {
  const { took, parts } = await slowly(ONE_PART, 20 * 1000, 15 * 60 * 1000);
  console.log(
    `one part at 20 KB/s: ${(took / 1000).toFixed(1)} s, ${parts} put(s)`,
  );
  assert.ok(took > 5 * 60 * 1000, `longer than today's limit: ${took} ms`);
  assert.equal(parts, 1, "it went up the first time");
});

test("four parts that share a slow line go up together", {
  skip: !LONG,
}, async () => {
  const { took, parts } = await slowly(FOUR_PARTS, 100 * 1000, 15 * 60 * 1000);
  console.log(
    `four parts at 100 KB/s in all: ${(took / 1000).toFixed(1)} s, ${parts} put(s)`,
  );
  assert.equal(parts, 4, "each went up the first time");
});

test("a part whose bytes stop is given up after five minutes and tried again", {
  skip: !LONG,
}, async () => {
  const gap = await stopped(ONE_PART, MIB, 10 * 60 * 1000);
  console.log(
    `a part stopped after 1 MiB was tried again after ${(gap / 1000).toFixed(1)} s`,
  );
  assert.ok(gap >= 5 * 60 * 1000, `not before the limit: ${gap} ms`);
  assert.ok(gap < 7 * 60 * 1000, `soon after it: ${gap} ms`);
});

test("in Chromium's own throttle, one part that takes longer than five minutes goes up", {
  skip: !LONG || engine !== "chromium",
}, async () => {
  const { took, parts } = await slowly(
    ONE_PART,
    20 * 1000,
    15 * 60 * 1000,
    "browser",
  );
  console.log(
    `one part at 20 KB/s, browser throttle: ${(took / 1000).toFixed(1)} s, ${parts} put(s)`,
  );
  assert.ok(took > 5 * 60 * 1000, `longer than today's limit: ${took} ms`);
  assert.equal(parts, 1, "it went up the first time");
});

test("in Chromium's own throttle, four parts that share a slow line go up together", {
  skip: !LONG || engine !== "chromium",
}, async () => {
  const { took, parts } = await slowly(
    FOUR_PARTS,
    100 * 1000,
    15 * 60 * 1000,
    "browser",
  );
  console.log(
    `four parts at 100 KB/s in all, browser throttle: ${(took / 1000).toFixed(1)} s, ${parts} put(s)`,
  );
  assert.equal(parts, 4, "each went up the first time");
});

test("four parts on a line too slow for four fall back to one at a time and go up", {
  skip: !LONG,
}, async () => {
  // 20 KB/s in all: each of four parts gets about 5 KB/s, too slow for
  // what sits in its socket's buffer after its last event to drain within
  // five minutes. After that failure the session puts one part at a time.
  const { took, parts } = await slowly(FOUR_PARTS, 20 * 1000, 75 * 60 * 1000);
  console.log(
    `four parts at 20 KB/s in all: ${(took / 1000).toFixed(1)} s, ${parts} put(s)`,
  );
  assert.ok(parts > 4, `some part was tried again: ${parts} puts`);
});
