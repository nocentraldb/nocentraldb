// A stored file above the browser's cache limit (RFC 0022, "Large files in
// a browser"; RFC 0009, "The cache limit in a browser"; NOC-1084): `add`
// seals the Blob as it reads it, twice, and uploads each part as it goes,
// with no sealed copy on OPFS. The file reads `remote` on the writer,
// which opens it with `save`, `keep` refuses it there with `notCacheable`,
// and another device keeps it. A reload during the upload ends it, leaves
// nothing behind, and the next `add` goes through. The writer's limit is
// 1 MiB here, so a file of a few MiB is above it.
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
  setUp,
} from "./storedFilesTabsKit.mjs";

setUp();

const LIMIT = 1024 * 1024;

// Two parts of 8 MiB, the second short.
const SIZE = 9 * 1024 * 1024;

/** Adds a Blob of `size` bytes in `space` from `page` and sets it on a new task: { task, state, local }. */
const addLarge = (page, space, size) =>
  page.evaluate(
    async ({ space, size, BYTES_OF }) => {
      const bytesOf = new Function(`return ${BYTES_OF}`)();
      const project = await window.db.spaces.get(space);
      const file = await project.files.add(new Blob([bytesOf(size)]), {
        name: "film.mov",
        type: "video/quicktime",
      });
      const { ids } = await project.create(window.model.tasks, {
        title: "large",
        status: "open",
        priority: 1,
        original: file,
      });
      const opened = await project.files.open(file);
      return {
        task: ids[0],
        state: opened.state,
        local: await window.db.files.localSize(),
      };
    },
    { space, size, BYTES_OF },
  );

/** What `page` gets of the task's file: keep's error code, and the digest `save` writes. */
const keepAndSave = (page, space, task) =>
  page.evaluate(
    async ({ space, task }) => {
      const project = await window.db.spaces.get(space);
      const read = await project.get(window.model.tasks, task);
      const kept = await project.files.keep(read.original).then(
        () => null,
        (error) => error.code,
      );
      const chunks = [];
      await project.files.save(
        read.original,
        new WritableStream({ write: (chunk) => chunks.push(chunk) }),
      );
      const bytes = new Uint8Array(await new Blob(chunks).arrayBuffer());
      const digest = new Uint8Array(
        await crypto.subtle.digest("SHA-256", bytes),
      );
      return { kept, size: bytes.length, digest: Array.from(digest) };
    },
    { space, task },
  );

test("a file above the cache limit goes up as it is read, reads remote on the writer, and the other device keeps it", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy, 1, { fileCacheLimit: LIMIT });
  try {
    const writer = setup.adders[0].page;
    const reader = setup.reader[0].page;
    const added = await addLarge(writer, setup.space, SIZE);
    assert.equal(added.state, "remote", "the writer keeps no copy");
    assert.equal(added.local, 0, "nothing of it on OPFS");

    const expected = await digestOf(bytesOf(SIZE));
    assert.deepEqual(
      await keepAndSave(writer, setup.space, added.task),
      { kept: "notCacheable", size: SIZE, digest: expected },
      "the writer opens it with save, and keep refuses it",
    );
    assert.deepEqual(
      await keptByReader(reader, setup.space, added.task),
      { state: "here", size: SIZE, digest: expected },
      "the other device keeps it, under its own limit",
    );
    assert.deepEqual(setup.adders[0].errors, []);
    assert.deepEqual(setup.reader[0].errors, []);
  } finally {
    await setup.close();
    await proxy.close();
  }
});

test("a reload during the upload of a file above the cache limit leaves nothing behind, and the next add goes through", async () => {
  const proxy = await startProxy();
  const setup = await relayed(proxy, 1, { fileCacheLimit: LIMIT });
  try {
    const writer = setup.adders[0].page;
    // The add begins, and the tab reloads before it can answer.
    await writer.evaluate(
      ({ space, size, BYTES_OF }) => {
        const bytesOf = new Function(`return ${BYTES_OF}`)();
        window.pending = window.db.spaces
          .get(space)
          .then((project) =>
            project.files.add(new Blob([bytesOf(size)]), { name: "cut.bin" }),
          );
      },
      { space: setup.space, size: SIZE, BYTES_OF },
    );
    await writer.reload();
    await writer.waitForFunction(() => window.ready === true);
    // The second tab of the origin holds the database now; it adds again.
    const other = setup.adders[1].page;
    await eventually(
      () =>
        other.evaluate(async () =>
          (await window.db.files.localSize()) === 0 ? true : "a copy left",
        ),
      "nothing of the cut upload is kept",
    );
    // The tab that took over connects first: an add above the limit
    // needs the relay, and is refused with unavailable while it cannot
    // reach it.
    await eventually(
      () =>
        other.evaluate(
          () =>
            window.db.sync.current().connection === "connected" ||
            window.db.sync.current().connection,
        ),
      "the tab that took over is connected",
    );
    const added = await addLarge(other, setup.space, SIZE);
    assert.equal(added.state, "remote");
    assert.equal(added.local, 0);
  } finally {
    await setup.close();
    await proxy.close();
  }
});
