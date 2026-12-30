// A document with a stored file moved to another space from a database on
// OPFS (RFC 0016, "What a move is"; RFC 0022; NOC-853, NOC-954): the move
// copies the file into the new space, and afterwards both devices read the
// moved object's file there with the same bytes. Moved back, the old
// space reads it again (NOC-581).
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
import {
  BYTES_OF,
  bytesOf,
  digestOf,
  eventually,
  opened,
  setUp,
} from "./storedFilesTabsKit.mjs";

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

test("a document with a stored file moved back into its old space reads the same bytes there on both devices", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy);
  try {
    const writer = setup.adders[0].page;
    const reader = setup.reader[0].page;
    const other = await sharedSpace(writer, reader);
    const task = await addAndWriteIn(writer, setup.space, SIZE);
    const expected = await digestOf(bytesOf(SIZE));
    await move(writer, setup.space, other, task);

    // NOC-581: the move back goes through, and the old space's store still
    // holds the file.
    const back = await move(writer, other, setup.space, task);
    assert.deepEqual(back, { notice: "objectMoved", ids: [task] });

    assert.deepEqual(
      await opened(writer, setup.space, task),
      { state: "here", size: SIZE, digest: expected },
      "the writer reads the file in the old space again",
    );
    assert.deepEqual(
      await keptByReader(reader, setup.space, task),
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

/** Adds two Blobs of `sizes` in `space` from `page` and sets them on one task as `original` and `thumb`; answers the task's id. */
const addTwoIn = (page, space, sizes) =>
  page.evaluate(
    async ({ space, sizes, BYTES_OF }) => {
      const bytesOf = new Function(`return ${BYTES_OF}`)();
      const project = await window.db.spaces.get(space);
      const add = (size) =>
        project.files.add(new Blob([bytesOf(size)]), { type: "image/jpeg" });
      const { ids } = await project.create(window.model.tasks, {
        title: "two images",
        status: "open",
        priority: 1,
        original: await add(sizes[0]),
        thumb: await add(sizes[1]),
      });
      return ids[0];
    },
    { space, sizes, BYTES_OF },
  );

/** Waits until `page` holds the task in `space`, keeps the file of its `field`, and answers its state, size and digest. */
const keptOn = async (page, space, task, field) => {
  await eventually(
    () =>
      page.evaluate(
        async ({ space, task, field }) => {
          try {
            const project = await window.db.spaces.get(space);
            const read = await project.get(window.model.tasks, task);
            return read?.[field] ? true : "not there yet";
          } catch (error) {
            return error.code ?? String(error);
          }
        },
        { space, task, field },
      ),
    `the device holds the task's ${field}`,
  );
  return page.evaluate(
    async ({ space, task, field }) => {
      const project = await window.db.spaces.get(space);
      const read = await project.get(window.model.tasks, task);
      await project.files.keep(read[field]);
      const opened = await project.files.open(read[field]);
      const bytes = await opened.bytes();
      const digest = new Uint8Array(
        await crypto.subtle.digest("SHA-256", bytes),
      );
      return {
        state: opened.state,
        size: bytes.length,
        digest: Array.from(digest),
      };
    },
    { space, task, field },
  );
};

test("a document with two stored files moves with both, and both devices read each in the new space", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy);
  try {
    const writer = setup.adders[0].page;
    const reader = setup.reader[0].page;
    const other = await sharedSpace(writer, reader);
    const sizes = [160 * 1024, 32 * 1024];
    const task = await addTwoIn(writer, setup.space, sizes);
    const moved = await move(writer, setup.space, other, task);
    assert.deepEqual(moved, { notice: "objectMoved", ids: [task] });
    for (const [field, size] of [
      ["original", sizes[0]],
      ["thumb", sizes[1]],
    ]) {
      const expected = {
        state: "here",
        size,
        digest: await digestOf(bytesOf(size)),
      };
      assert.deepEqual(
        await keptOn(writer, other, task, field),
        expected,
        `the writer reads ${field} in the new space`,
      );
      assert.deepEqual(
        await keptOn(reader, other, task, field),
        expected,
        `the other device reads ${field} there too`,
      );
    }
    assert.deepEqual(setup.adders[0].errors, []);
    assert.deepEqual(setup.reader[0].errors, []);
  } finally {
    await setup.close();
    await proxy.close();
  }
});

test("a device that holds the file only at the relay moves its document, and both devices read the file in the new space", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy);
  try {
    const writer = setup.adders[0].page;
    const reader = setup.reader[0].page;
    const other = await sharedSpace(writer, reader);
    const task = await addAndWriteIn(writer, setup.space, SIZE);
    // The other device holds the task but never kept its file.
    await eventually(
      () =>
        reader.evaluate(
          async ({ space, task }) => {
            try {
              const project = await window.db.spaces.get(space);
              return (await project.get(window.model.tasks, task))
                ? true
                : "not there yet";
            } catch (error) {
              return error.code ?? String(error);
            }
          },
          { space: setup.space, task },
        ),
      "the other device holds the task",
    );
    await eventually(
      () =>
        reader.evaluate(async (space) => {
          try {
            await window.db.spaces.get(space);
            return true;
          } catch (error) {
            return error.code ?? String(error);
          }
        }, other),
      "the other device holds the new space",
    );
    const moved = await move(reader, setup.space, other, task);
    assert.deepEqual(moved, { notice: "objectMoved", ids: [task] });
    const expected = {
      state: "here",
      size: SIZE,
      digest: await digestOf(bytesOf(SIZE)),
    };
    assert.deepEqual(
      await keptOn(reader, other, task, "original"),
      expected,
      "the device that moved it loads the file in the new space",
    );
    assert.deepEqual(
      await keptOn(writer, other, task, "original"),
      expected,
      "the writer reads it there too",
    );
    assert.deepEqual(setup.adders[0].errors, []);
    assert.deepEqual(setup.reader[0].errors, []);
  } finally {
    await setup.close();
    await proxy.close();
  }
});

/** Puts a file, or takes it away again, where the database `db` of `page`'s origin keeps the stored files of `space`, so that none can be written there. */
const blocked = (page, db, space, block) =>
  page.evaluate(
    async ({ db, space, block }) => {
      const root = await navigator.storage.getDirectory();
      const files = await root.getDirectoryHandle(".nocentraldb-files", {
        create: true,
      });
      const folder = await files.getDirectoryHandle(db, { create: true });
      if (block) await folder.getFileHandle(space, { create: true });
      else await folder.removeEntry(space);
    },
    { db, space, block },
  );

/** The names of the files being added or copied in `page`'s origin, as OPFS lists them. */
const adding = (page) =>
  page.evaluate(async () => {
    const names = [];
    const walk = async (dir) => {
      for await (const [name, handle] of dir.entries()) {
        if (handle.kind === "directory") await walk(handle);
        else if (name.endsWith(".adding")) names.push(name);
      }
    };
    const root = await navigator.storage.getDirectory();
    await walk(await root.getDirectoryHandle(".nocentraldb-files"));
    return names;
  });

test("a move whose copy cannot be written leaves the document readable where it was, and a second move goes through", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy);
  try {
    const writer = setup.adders[0].page;
    const reader = setup.reader[0].page;
    const other = await sharedSpace(writer, reader);
    const task = await addAndWriteIn(writer, setup.space, SIZE);
    const expected = {
      state: "here",
      size: SIZE,
      digest: await digestOf(bytesOf(SIZE)),
    };
    await blocked(writer, "files", other, true);

    const refused = await move(writer, setup.space, other, task).then(
      () => "moved",
      (error) => error.code ?? String(error),
    );
    assert.notEqual(refused, "moved", "the move fails");
    assert.deepEqual(
      await opened(writer, setup.space, task),
      expected,
      "the document reads its file where it was",
    );
    assert.deepEqual(await adding(writer), [], "no copy is left behind");

    await blocked(writer, "files", other, false);
    const moved = await move(writer, setup.space, other, task);
    assert.deepEqual(moved, { notice: "objectMoved", ids: [task] });
    assert.deepEqual(
      await opened(writer, other, task),
      expected,
      "the second move reads the file in the new space",
    );
    assert.deepEqual(
      await keptOn(reader, other, task, "original"),
      expected,
      "the other device reads it there too",
    );
    assert.deepEqual(setup.adders[0].errors, []);
    assert.deepEqual(setup.reader[0].errors, []);
  } finally {
    await setup.close();
    await proxy.close();
  }
});
