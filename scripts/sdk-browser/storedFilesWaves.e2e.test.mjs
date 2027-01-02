// A tab's stored files go up one wave at a time (NOC-1110): the session
// asks for and puts at most as many parts as go up at once, then reads what
// arrived before the next wave. Before, it put every part of the space's
// waiting files before it read again, so a change from another device
// waited for the whole upload.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it, once per
// engine.
import assert from "node:assert/strict";
import { test } from "node:test";
import { startProxy } from "./relayProxy.mjs";
import { addAndWriteIn, relayed } from "./storedFilesRelayKit.mjs";
import { eventually, setUp } from "./storedFilesTabsKit.mjs";

setUp();

/** More small files than go up at once: two waves of one part each. */
const FILES = 8;

/** One wave: as many parts as go up at once. */
const WAVE = 4;

/** The size of a part a file goes up in (crates/ncdb-core, `sealed_file::PART`). */
const UPLOAD_PART = 8 * 1024 * 1024;

/** What `page` reads now of the space's files waiting and the database's unconfirmed changes. */
const counts = (page, space) =>
  page.evaluate(async (space) => {
    const project = await window.db.spaces.get(space);
    return {
      filesWaiting: project.status.current().filesWaiting,
      unconfirmed: window.db.sync.current().unconfirmed,
    };
  }, space);

/** Whether `page` holds the task `task` of `space`. */
const holds = (page, space, task) =>
  page.evaluate(
    async ({ space, task }) => {
      const project = await window.db.spaces.get(space);
      return (await project.get(window.model.tasks, task)) !== undefined;
    },
    { space, task },
  );

test("another device's change reaches a tab between two waves of its files", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy);
  try {
    const writer = setup.adders[0].page;
    const reader = setup.reader[0].page;
    await eventually(
      async () =>
        (await counts(writer, setup.space)).unconfirmed === 0 || "unconfirmed",
      "the space's own changes are confirmed",
    );
    // Written while sync is paused, so that the next push finds every
    // file waiting.
    await writer.evaluate(() => window.db.sync.pause());
    for (let i = 0; i < FILES; i += 1) {
      await addAndWriteIn(writer, setup.space, 64 * 1024);
    }
    proxy.holdPartsAfter(0);
    await writer.evaluate(() => window.db.sync.resume());
    await eventually(
      () => proxy.held() === WAVE || `held ${proxy.held()}`,
      "the first wave is held",
    );
    const task = await reader.evaluate(async (space) => {
      const project = await window.db.spaces.get(space);
      const { ids } = await project.create(window.model.tasks, {
        title: "from the reader",
        status: "open",
        priority: 1,
      });
      return ids[0];
    }, setup.space);
    await eventually(
      async () =>
        (await counts(reader, setup.space)).unconfirmed === 0 || "unconfirmed",
      "the relay holds the reader's change",
    );

    // The first wave goes on, and every part after it is held.
    proxy.release();
    proxy.holdPartsAfter(WAVE);
    await eventually(
      () => proxy.held() > 0 || "nothing held",
      "the second wave is held",
    );
    await eventually(
      async () => (await holds(writer, setup.space, task)) || "not arrived",
      "the reader's change reaches the tab while the second wave is held",
    );

    proxy.release();
    await eventually(async () => {
      const now = await counts(writer, setup.space);
      return (now.filesWaiting === 0 && now.unconfirmed === 0) || now;
    }, "every file goes up");
    assert.deepEqual(setup.adders[0].errors, []);
  } finally {
    await setup.close();
    await proxy.close();
  }
});

test("another device's change reaches a tab before the last wave of a file of five parts", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy);
  try {
    const writer = setup.adders[0].page;
    const reader = setup.reader[0].page;
    await eventually(
      async () =>
        (await counts(writer, setup.space)).unconfirmed === 0 || "unconfirmed",
      "the space's own changes are confirmed",
    );
    proxy.holdPartsAfter(0);
    // Five parts: four in the first wave, one in the second.
    await addAndWriteIn(writer, setup.space, WAVE * UPLOAD_PART + 100_000);
    await eventually(
      () => proxy.held() === WAVE || `held ${proxy.held()}`,
      "the first wave is held",
    );
    const task = await reader.evaluate(async (space) => {
      const project = await window.db.spaces.get(space);
      const { ids } = await project.create(window.model.tasks, {
        title: "from the reader",
        status: "open",
        priority: 1,
      });
      return ids[0];
    }, setup.space);
    await eventually(
      async () =>
        (await counts(reader, setup.space)).unconfirmed === 0 || "unconfirmed",
      "the relay holds the reader's change",
    );

    proxy.release();
    proxy.holdPartsAfter(WAVE);
    await eventually(
      () => proxy.held() > 0 || "nothing held",
      "the file's last part is held",
    );
    await eventually(
      async () => (await holds(writer, setup.space, task)) || "not arrived",
      "the reader's change reaches the tab before the file is up",
    );
    assert.equal((await counts(writer, setup.space)).filesWaiting, 1);

    proxy.release();
    await eventually(async () => {
      const now = await counts(writer, setup.space);
      return (now.filesWaiting === 0 && now.unconfirmed === 0) || now;
    }, "the file goes up");
    assert.deepEqual(setup.adders[0].errors, []);
  } finally {
    await setup.close();
    await proxy.close();
  }
});
