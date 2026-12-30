// A document with a stored file moved to another space from a database on
// OPFS (RFC 0016, "What a move is"; RFC 0022; NOC-853, NOC-954): the move
// copies the file into the new space, and afterwards both devices read the
// moved object's file there with the same bytes.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it, once per
// engine.
import assert from "node:assert/strict";
import { test } from "node:test";
import { startProxy } from "./relayProxy.mjs";
import {
  addAndWriteIn,
  keptByReader,
  relayed,
  sharedSpace,
} from "./storedFilesRelayKit.mjs";
import { bytesOf, digestOf, opened, setUp } from "./storedFilesTabsKit.mjs";

setUp();

/** Moves `task` from `from` to `to` on `page`; answers the move's notice and its ids. */
const move = (page, from, to, task) =>
  page.evaluate(
    async ({ from, to, task }) => {
      const source = await window.db.spaces.get(from);
      const destination = await window.db.spaces.get(to);
      const read = await source.get(window.model.tasks, task);
      const moved = await source.move([read], destination);
      return { notice: moved.notice.code, ids: moved.ids };
    },
    { from, to, task },
  );

const SIZE = 192 * 1024;

test("a document with a stored file moved to another space reads the same bytes there on both devices", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy);
  try {
    const writer = setup.adders[0].page;
    const reader = setup.reader[0].page;
    const other = await sharedSpace(writer, reader);
    const task = await addAndWriteIn(writer, setup.space, SIZE);
    const expected = await digestOf(bytesOf(SIZE));
    // The other device holds the file before the move.
    assert.deepEqual(await keptByReader(reader, setup.space, task), {
      state: "here",
      size: SIZE,
      digest: expected,
    });

    const moved = await move(writer, setup.space, other, task);
    assert.deepEqual(moved, { notice: "objectMoved", ids: [task] });

    assert.deepEqual(
      await opened(writer, other, task),
      { state: "here", size: SIZE, digest: expected },
      "the writer reads the moved file in the new space",
    );
    assert.deepEqual(
      await keptByReader(reader, other, task),
      { state: "here", size: SIZE, digest: expected },
      "the other device reads it there too",
    );
    assert.deepEqual(setup.adders[0].errors, []);
    assert.deepEqual(setup.reader[0].errors, []);
  } finally {
    await setup.close();
    await proxy.close();
  }
});
