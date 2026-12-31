// The counts right after a write resolves (NOC-1098): a write that sets a
// stored file the relay has not committed yet leaves one file waiting and
// one unconfirmed change, and `space.status`, `db.sync` and
// `db.durability` already count both when the write's promise resolves,
// not a few milliseconds later. A fresh handle of a space whose file the
// relay committed reads no file waiting, not a stale one first.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it, once per
// engine.
import assert from "node:assert/strict";
import { test } from "node:test";
import { startProxy } from "./relayProxy.mjs";
import { relayed } from "./storedFilesRelayKit.mjs";
import { BYTES_OF, eventually, setUp } from "./storedFilesTabsKit.mjs";

setUp();

/** Adds a file of `size` bytes in `space` from `page`, sets it on a new task, and answers the counts read in the same turn the write resolved. */
const writeAndCount = (page, space, size) =>
  page.evaluate(
    async ({ space, size, BYTES_OF }) => {
      const bytesOf = new Function(`return ${BYTES_OF}`)();
      const project = await window.db.spaces.get(space);
      const file = await project.files.add(new Blob([bytesOf(size)]), {
        type: "image/jpeg",
      });
      await project.create(window.model.tasks, {
        title: "photo",
        status: "open",
        priority: 1,
        original: file,
      });
      return {
        filesWaiting: project.status.current().filesWaiting,
        unconfirmed: window.db.sync.current().unconfirmed,
        durable: window.db.durability.current().unconfirmed,
      };
    },
    { space, size, BYTES_OF },
  );

/** What `page` reads now of the space's files waiting and the database's unconfirmed changes. */
const counts = (page, space) =>
  page.evaluate(async (space) => {
    const project = await window.db.spaces.get(space);
    return {
      filesWaiting: project.status.current().filesWaiting,
      unconfirmed: window.db.sync.current().unconfirmed,
    };
  }, space);

test("the counts already hold a write when it resolves, and a fresh handle reads no stale file waiting", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy);
  try {
    const writer = setup.adders[0].page;
    await eventually(
      async () =>
        (await counts(writer, setup.space)).unconfirmed === 0 ||
        "unconfirmed",
      "the space's own changes are confirmed",
    );
    proxy.holdPartsAfter(0);
    assert.deepEqual(
      await writeAndCount(writer, setup.space, 64 * 1024),
      { filesWaiting: 1, unconfirmed: 1, durable: 1 },
      "the write is counted when it resolves",
    );

    proxy.release();
    await eventually(async () => {
      const now = await counts(writer, setup.space);
      return (now.filesWaiting === 0 && now.unconfirmed === 0) || now;
    }, "the relay committed the file and confirmed the change");
    const fresh = await writer.evaluate(async (space) => {
      const project = await window.db.spaces.get(space);
      return project.status.current().filesWaiting;
    }, setup.space);
    assert.equal(fresh, 0, "a fresh handle reads no file waiting");
    assert.deepEqual(setup.adders[0].errors, []);
  } finally {
    await setup.close();
    await proxy.close();
  }
});
