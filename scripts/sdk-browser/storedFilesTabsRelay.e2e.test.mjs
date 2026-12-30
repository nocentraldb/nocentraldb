// Stored files on OPFS across the tabs of one origin, through the relay
// (RFC 0022, "On a member" and "On the relay"; NOC-853): an upload or a
// download whose owning tab closes, crashes or is hidden midway is finished
// by the tab that takes the database over, from what already went up or
// from its `.part`. The relay sits behind a proxy that counts and holds
// back its parts and downloads.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it, once per
// engine.
import assert from "node:assert/strict";
import { test } from "node:test";
import { engineFrom } from "./engine.mjs";
import { startRelay } from "./relay.mjs";
import { startProxy } from "./relayProxy.mjs";
import {
  BYTES_OF,
  bytesOf,
  digestOf,
  env,
  eventually,
  hide,
  opened,
  PART,
  setUp,
  tab,
} from "./storedFilesTabsKit.mjs";

setUp();

/**
 * Two tabs of one origin that add files, and a reader in another browser
 * context, all syncing through the local relay behind `proxy`; the reader
 * is a writer of a space the adders created. Answers { adders, reader,
 * space, relay, close }.
 */
const relayed = async (proxy, readers = 1) => {
  const adding = await env.browser.newContext();
  const first = await tab(adding, "files", true);
  const invitation = await first.page.evaluate(async () =>
    String(await window.db.invitation()),
  );
  const relay = await startRelay([
    "--public-url",
    proxy.url,
    "--allow-invitation",
    invitation,
  ]);
  proxy.to(Number(new URL(relay.url).port));
  await first.page.evaluate((url) => window.giveRelay(url), proxy.ws);
  const second = await tab(adding, "files", proxy.ws);
  const reading = await env.browser.newContext();
  const reader = [];
  for (let i = 0; i < readers; i += 1) {
    reader.push(await tab(reading, "reader", proxy.ws));
  }
  const asked = await reader[0].page.evaluate(async () =>
    String(await window.db.invitation()),
  );
  const space = await first.page.evaluate(async (asked) => {
    const space = await window.db.spaces.create();
    const invited = window.nc.invitation(asked);
    const fingerprint = await space.members
      .add(invited, { role: "writer" })
      .catch((error) => error.fingerprint);
    await space.members.add(invited, { role: "writer", fingerprint });
    return space.id;
  }, asked);
  return {
    adders: [first, second],
    reader,
    space,
    relay,
    close: async () => {
      await adding.close();
      await reading.close();
      relay.stop();
    },
  };
};

/** Adds a Blob of `size` bytes in `space` from `page` and sets it on a task; answers the task's id. */
const addAndWriteIn = (page, space, size) =>
  page.evaluate(
    async ({ space, size, BYTES_OF }) => {
      const bytesOf = new Function(`return ${BYTES_OF}`)();
      const project = await window.db.spaces.get(space);
      const file = await project.files.add(new Blob([bytesOf(size)]), {
        type: "image/jpeg",
      });
      const { ids } = await project.create(window.model.tasks, {
        title: "uploaded",
        status: "open",
        priority: 1,
        original: file,
      });
      return ids[0];
    },
    { space, size, BYTES_OF },
  );

/** Waits until the reader holds the task, keeps its file, and answers what `opened` answers. */
const keptByReader = async (page, space, task) => {
  await eventually(
    () =>
      page.evaluate(
        async ({ space, task }) => {
          try {
            const project = await window.db.spaces.get(space);
            const read = await project.get(window.model.tasks, task);
            return read?.original ? true : "no task yet";
          } catch (error) {
            return error.code ?? String(error);
          }
        },
        { space, task },
      ),
    "the reader holds the task",
  );
  await page.evaluate(
    async ({ space, task }) => {
      const project = await window.db.spaces.get(space);
      const read = await project.get(window.model.tasks, task);
      await project.files.keep(read.original);
    },
    { space, task },
  );
  return opened(page, space, task);
};

/** The sizes of the `.part` files in the database folders of `page`'s origin, as OPFS lists them. */
const partSizes = (page) =>
  page.evaluate(async () => {
    const sizes = [];
    const walk = async (dir) => {
      for await (const [name, handle] of dir.entries()) {
        if (handle.kind === "directory") await walk(handle);
        else if (name.endsWith(".part"))
          sizes.push((await handle.getFile()).size);
      }
    };
    const root = await navigator.storage.getDirectory();
    // Before the first file call the store's folder is not there yet.
    const folder = await root
      .getDirectoryHandle(".nocentraldb-files")
      .catch(() => null);
    if (folder) await walk(folder);
    return sizes;
  });

// A sealed file goes to the relay in parts of 8 MiB (RFC 0022, "On the
// relay"), so a file of 17 MiB has three.
const THREE_PARTS = 17 * 1024 * 1024;

/** The parts the proxy saw uploaded. */
const partsUp = (proxy) =>
  proxy.requests.filter((r) => r.kind === "parts" && r.method === "PUT");

test("an upload whose owner closes after its first part is finished by the tab that takes over, and another member reads the file", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy);
  try {
    const [first, second] = setup.adders;
    proxy.holdPartsAfter(1);
    const task = await addAndWriteIn(first.page, setup.space, THREE_PARTS);
    await eventually(
      () => (proxy.held() > 0 ? true : `${partsUp(proxy).length} parts`),
      "the second part is held at the relay",
    );
    await first.page.close();
    // The second tab takes the database over with a call of its own.
    await second.page.evaluate(() => window.db.spaces.list());
    proxy.release();
    const got = await keptByReader(setup.reader[0].page, setup.space, task);
    assert.equal(got.state, "here");
    assert.equal(got.size, THREE_PARTS);
    assert.deepEqual(got.digest, await digestOf(bytesOf(THREE_PARTS)));
    assert.deepEqual(second.errors, []);
  } finally {
    await setup.close();
    await proxy.close();
  }
});

// Only Chromium can end a tab without warning (`Page.crash`, over its
// DevTools protocol): no pagehide runs, and nobody gives the database or
// its OPFS handles up in order. Firefox and WebKit have no such command in
// Playwright, so there the clean close above stands for it.
const crashes = engineFrom(process.env) === "chromium";

test("an upload whose owner crashes after its first part is finished by the tab that takes over, without storageFailed", {
  skip: crashes
    ? false
    : "only Chromium can crash a page in Playwright; the clean close above covers this engine",
}, async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy);
  try {
    const [first, second] = setup.adders;
    proxy.holdPartsAfter(1);
    const task = await addAndWriteIn(first.page, setup.space, THREE_PARTS);
    await eventually(
      () => (proxy.held() > 0 ? true : `${partsUp(proxy).length} parts`),
      "the second part is held at the relay",
    );
    const crashed = new Promise((resolve) => first.page.on("crash", resolve));
    const devtools = await first.page.context().newCDPSession(first.page);
    devtools.send("Page.crash").catch(() => {});
    await crashed;
    let answer;
    await eventually(async () => {
      answer = await second.page.evaluate(() =>
        window.db.spaces.list().then(
          () => "taken over",
          (error) => error.code ?? String(error),
        ),
      );
      return answer === "taken over" ? true : answer;
    }, "the second tab takes the database over");
    proxy.release();
    const got = await keptByReader(setup.reader[0].page, setup.space, task);
    assert.equal(got.state, "here");
    assert.deepEqual(got.digest, await digestOf(bytesOf(THREE_PARTS)));
    assert.deepEqual(second.errors, []);
  } finally {
    await setup.close();
    await proxy.close();
  }
});

test("a download whose owner closes midway goes on from its .part in the tab that takes over, which a keep waited in", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy, 2);
  try {
    const size = 3 * PART;
    const task = await addAndWriteIn(setup.adders[0].page, setup.space, size);
    const [owner, other] = setup.reader;
    await eventually(
      () =>
        other.page.evaluate(
          async ({ space, task }) => {
            try {
              const project = await window.db.spaces.get(space);
              const read = await project.get(window.model.tasks, task);
              return read?.original ? true : "no task yet";
            } catch (error) {
              return error.code ?? String(error);
            }
          },
          { space: setup.space, task },
        ),
      "the reader holds the task",
    );
    // The download pauses after its first MiB, while the second tab's keep
    // waits for it through the owner.
    proxy.holdFilesAfter(PART);
    await other.page.evaluate(
      async ({ space, task }) => {
        const project = await window.db.spaces.get(space);
        const read = await project.get(window.model.tasks, task);
        window.kept = project.files.keep(read.original).then(
          () => "kept",
          (error) => error.code ?? String(error),
        );
      },
      { space: setup.space, task },
    );
    await eventually(
      () => (proxy.held() > 0 ? true : "not held yet"),
      "the download is held after its first MiB",
    );
    // Some engines hand the body on later than others: the owner closes
    // only once its `.part` holds some of what came.
    await eventually(async () => {
      const sizes = await partSizes(other.page);
      return sizes.some((size) => size > 0) ? true : JSON.stringify(sizes);
    }, "the .part holds the bytes that came");
    await owner.page.close();
    await other.page.evaluate(() => window.db.spaces.list());
    proxy.release();
    assert.equal(await other.page.evaluate(() => window.kept), "kept");
    const got = await opened(other.page, setup.space, task);
    assert.equal(got.state, "here");
    assert.deepEqual(got.digest, await digestOf(bytesOf(size)));
    const downloads = proxy.requests.filter(
      (r) => r.kind === "files" && r.method === "GET",
    );
    assert.equal(downloads[0].from, 0, "the first download began at 0");
    const resumed = downloads.slice(1).map((r) => r.from);
    assert.ok(
      resumed.length > 0 && resumed.every((from) => from > 0 && from <= PART),
      `the new core went on from its .part: ${JSON.stringify(resumed)}`,
    );
  } finally {
    await setup.close();
    await proxy.close();
  }
});

test("a download whose owner is hidden midway goes on from its .part in the tab that takes over", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy, 2);
  try {
    const size = 3 * PART;
    const task = await addAndWriteIn(setup.adders[0].page, setup.space, size);
    const [owner, other] = setup.reader;
    await eventually(
      () =>
        other.page.evaluate(
          async ({ space, task }) => {
            try {
              const project = await window.db.spaces.get(space);
              const read = await project.get(window.model.tasks, task);
              return read?.original ? true : "no task yet";
            } catch (error) {
              return error.code ?? String(error);
            }
          },
          { space: setup.space, task },
        ),
      "the reader holds the task",
    );
    proxy.holdFilesAfter(PART);
    await other.page.evaluate(
      async ({ space, task }) => {
        const project = await window.db.spaces.get(space);
        const read = await project.get(window.model.tasks, task);
        window.kept = project.files.keep(read.original).then(
          () => "kept",
          (error) => error.code ?? String(error),
        );
      },
      { space: setup.space, task },
    );
    await eventually(async () => {
      const sizes = await partSizes(other.page);
      return proxy.held() > 0 && sizes.some((size) => size > 0)
        ? true
        : JSON.stringify(sizes);
    }, "the download is held, and its .part holds what came");
    // The owner's page is hidden, as a phone hides it: it gives the
    // database up, and its worker lives on, with its download still held
    // at the relay. The tab taking over opens the `.part` all the same and
    // goes on from it, before anything is released.
    const before = proxy.requests.filter((r) => r.kind === "files").length;
    await hide(owner.page);
    await other.page.evaluate(() => window.db.spaces.list());
    await eventually(async () => {
      const resumed = proxy.requests
        .filter((r) => r.kind === "files")
        .slice(before);
      if (resumed.length > 0) return true;
      const kept = await other.page.evaluate(() =>
        Promise.race([window.kept, Promise.resolve("waiting")]),
      );
      return kept === "waiting" ? "no download in the new core yet" : kept;
    }, "the tab that took over downloads on from the .part");
    const resumed = proxy.requests
      .filter((r) => r.kind === "files")
      .slice(before)
      .map((r) => r.from);
    assert.ok(
      resumed.every((from) => from > 0 && from <= PART),
      `it went on from its .part: ${JSON.stringify(resumed)}`,
    );
    proxy.release();
    assert.equal(await other.page.evaluate(() => window.kept), "kept");
    const got = await opened(other.page, setup.space, task);
    assert.equal(got.state, "here");
    assert.deepEqual(got.digest, await digestOf(bytesOf(size)));
  } finally {
    await setup.close();
    await proxy.close();
  }
});
