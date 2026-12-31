// A stored file's parts on a slow line in the browser (NOC-1017). A part
// goes up through XMLHttpRequest: while its bytes are handed over it
// fails after 30 s without progress, however long it takes; after its last
// byte it waits for the answer as long as its URL had left, today's limit,
// since the socket's buffer still drains. The proxy in front of the local
// relay sends the parts' bodies at a rate all parts share, or stops them.
//
// The short cases run in each engine. The long ones take several minutes
// each and run only with SDK_BROWSER_LONG_PARTS=1; their numbers are in
// the pull request of NOC-1017.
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

test("a part whose bytes keep moving goes up, though its last megabytes drain for longer than the idle time", async () => {
  // 100 KB/s: the browser hands about 4 MB to the socket at once, which
  // drains for about 40 s after the last progress event (in Chromium on
  // Linux; other systems buffer less).
  const { took, parts } = await slowly(ONE_PART, 100 * 1000, 4 * 60 * 1000);
  console.log(
    `one part at 100 KB/s: ${(took / 1000).toFixed(1)} s, ${parts} put(s)`,
  );
  assert.equal(parts, 1, "it went up the first time");
});

test("a part whose bytes stop is given up after the idle time and tried again", async () => {
  const gap = await stopped(ONE_PART, MIB, 3 * 60 * 1000);
  console.log(
    `a part stopped after 1 MiB was tried again after ${(gap / 1000).toFixed(1)} s`,
  );
  assert.ok(gap >= 29 * 1000, `not before the idle time: ${gap} ms`);
  assert.ok(
    gap < 2 * 60 * 1000,
    `long before today's limit of 5 min: ${gap} ms`,
  );
});

test("one part that takes longer than five minutes goes up while it keeps moving", {
  skip: !LONG,
}, async () => {
  const { took, parts } = await slowly(
    ONE_PART,
    20 * 1000,
    Number(process.env.SLOW_CAP ?? 15 * 60 * 1000),
  );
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

test("a part whose last bytes stop fails after today's limit, not after the idle time", {
  skip: !LONG,
}, async () => {
  // All but the last 100 KB fit through; the rest sits in the socket's
  // buffer, so every byte counts as handed over.
  const gap = await stopped(ONE_PART, ONE_PART - 100 * 1000, 10 * 60 * 1000);
  console.log(
    `a part whose last 100 KB stopped was tried again after ${(gap / 1000).toFixed(1)} s`,
  );
  assert.ok(gap >= 4.5 * 60 * 1000, `after today's limit: ${gap} ms`);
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
