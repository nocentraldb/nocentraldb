// A stored file set by an update on objects that already exist and that
// another device already holds (RFC 0022, "On a member"; NOC-853): the
// way an app imports the originals it keeps on a device, one object after
// another. The writer's database lives on OPFS; the other device reads
// each object's field and the file's bytes through the relay.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it, once per
// engine.
import assert from "node:assert/strict";
import { test } from "node:test";
import { startProxy } from "./relayProxy.mjs";
import { keptByReader, relayed } from "./storedFilesRelayKit.mjs";
import {
  BYTES_OF,
  bytesOf,
  digestOf,
  eventually,
  opened,
  setUp,
} from "./storedFilesTabsKit.mjs";

setUp();

/** Creates `count` tasks without a file in `space` from `page`; answers their ids. */
const createTasks = (page, space, count) =>
  page.evaluate(
    async ({ space, count }) => {
      const project = await window.db.spaces.get(space);
      const ids = [];
      for (let i = 0; i < count; i += 1) {
        const created = await project.create(window.model.tasks, {
          title: `photo ${i}`,
          status: "open",
          priority: i,
        });
        ids.push(created.ids[0]);
      }
      return ids;
    },
    { space, count },
  );

/** What `page` reads of the task: its title and whether it has a file; null while it does not hold it. */
const taskOn = (page, space, task) =>
  page.evaluate(
    async ({ space, task }) => {
      try {
        const project = await window.db.spaces.get(space);
        const read = await project.get(window.model.tasks, task);
        return read
          ? { title: read.title, file: Boolean(read.original) }
          : null;
      } catch {
        return null;
      }
    },
    { space, task },
  );

/** Adds a Blob of `size` bytes in `space` from `page` and sets it on the existing `task` by an update. */
const attachByUpdate = (page, space, task, size) =>
  page.evaluate(
    async ({ space, task, size, BYTES_OF }) => {
      const bytesOf = new Function(`return ${BYTES_OF}`)();
      const project = await window.db.spaces.get(space);
      const file = await project.files.add(new Blob([bytesOf(size)]), {
        name: `photo-${task}.jpg`,
        type: "image/jpeg",
      });
      await project.update(window.model.tasks, task, { original: file });
    },
    { space, task, size, BYTES_OF },
  );

// Small files of different sizes, so that each has bytes of its own.
const SIZES = [96 * 1024, 160 * 1024, 224 * 1024];

test("a file set by an update on objects another device already holds reaches that device, one object after another", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy);
  try {
    const writer = setup.adders[0].page;
    const reader = setup.reader[0].page;
    const tasks = await createTasks(writer, setup.space, SIZES.length);
    for (const task of tasks) {
      await eventually(async () => {
        const read = await taskOn(reader, setup.space, task);
        return read ? true : "not there yet";
      }, "the other device holds the task");
      assert.equal(
        (await taskOn(reader, setup.space, task)).file,
        false,
        "no file before the update",
      );
    }

    for (const [i, task] of tasks.entries()) {
      await attachByUpdate(writer, setup.space, task, SIZES[i]);
    }

    for (const [i, task] of tasks.entries()) {
      const expected = await digestOf(bytesOf(SIZES[i]));
      const mine = await opened(writer, setup.space, task);
      assert.deepEqual(
        mine,
        { state: "here", size: SIZES[i], digest: expected },
        "the writer reads its file",
      );
      const got = await keptByReader(reader, setup.space, task);
      assert.deepEqual(
        got,
        { state: "here", size: SIZES[i], digest: expected },
        "the other device reads the same bytes",
      );
      assert.deepEqual(
        await taskOn(reader, setup.space, task),
        { title: `photo ${i}`, file: true },
        "the update kept the other fields",
      );
    }
    assert.deepEqual(setup.adders[0].errors, []);
    assert.deepEqual(setup.reader[0].errors, []);
  } finally {
    await setup.close();
    await proxy.close();
  }
});
