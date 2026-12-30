// Stored files on OPFS across the tabs of one origin (RFC 0022, "On a
// member"; RFC 0006, "The browser"; NOC-853): the tab that owns the
// database keeps the files in `.nocentraldb-files/<name>`, every other tab
// reaches them through it, and a tab that takes the database over finds
// them there, also when it took over in the middle of an addition.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it, once per
// engine.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  addAndWrite,
  BYTES_OF,
  bytesOf,
  digestOf,
  env,
  eventually,
  hide,
  opened,
  PART,
  setUp,
  show,
  tab,
} from "./storedFilesTabsKit.mjs";

setUp();

test("a file one tab adds and writes, another tab opens with the same bytes", async () => {
  const context = await env.browser.newContext();
  const first = await tab(context);
  const second = await tab(context);
  const size = 300_000;
  const { space, task } = await addAndWrite(first.page, size);
  const got = await opened(second.page, space, task);
  assert.equal(got.state, "here");
  assert.equal(got.size, size);
  assert.deepEqual(got.digest, await digestOf(bytesOf(size)));
  assert.deepEqual(first.errors, []);
  assert.deepEqual(second.errors, []);
  await context.close();
});

/**
 * Starts adding a Blob of `size` bytes in `space` from `page`, without
 * waiting: the Blob gives its first part at once and every later one only
 * once the test calls `release(page)`. `window.sliced` lists where each
 * part the SDK read began.
 */
const startGatedAdd = (page, space, size) =>
  page.evaluate(
    async ({ space, size, BYTES_OF }) => {
      const bytesOf = new Function(`return ${BYTES_OF}`)();
      let open;
      window.gate = new Promise((resolve) => {
        open = resolve;
      });
      window.open = open;
      window.sliced = [];
      class Gated extends Blob {
        slice(start, end) {
          const part = super.slice(start, end);
          return {
            arrayBuffer: async () => {
              window.sliced.push(start);
              if (start > 0) await window.gate;
              return part.arrayBuffer();
            },
          };
        }
      }
      const project = await window.db.spaces.get(space);
      window.added = project.files.add(new Gated([bytesOf(size)])).then(
        async (file) => {
          const { ids } = await project.create(window.model.tasks, {
            title: "gated",
            status: "open",
            priority: 1,
            original: file,
          });
          return { task: ids[0] };
        },
        (error) => ({ error: error.code ?? String(error) }),
      );
    },
    { space, size, BYTES_OF },
  );

/** Lets the gated Blob of `page` give its later parts. */
const release = (page) => page.evaluate(() => window.open());

/** A new space created from `page`; answers its id. */
const newSpace = (page) =>
  page.evaluate(async () => (await window.db.spaces.create()).id);

test("after the owning tab closes, the tab that takes over still opens the file", async () => {
  const context = await env.browser.newContext();
  const first = await tab(context);
  const second = await tab(context);
  const size = 200_000;
  const { space, task } = await addAndWrite(first.page, size);
  await first.page.close();
  let got;
  await eventually(async () => {
    got = await opened(second.page, space, task).catch((error) =>
      String(error),
    );
    return typeof got === "object" ? true : got;
  }, "the second tab opens the file after the owner closed");
  assert.equal(got.state, "here");
  assert.deepEqual(got.digest, await digestOf(bytesOf(size)));
  assert.deepEqual(second.errors, []);
  await context.close();
});

test("a Blob whose owner closes after its first part is added whole by the tab that takes over", async () => {
  const context = await env.browser.newContext();
  const first = await tab(context);
  const second = await tab(context);
  const space = await newSpace(first.page);
  const size = 3 * PART + 1000;
  await startGatedAdd(second.page, space, size);
  await eventually(
    () =>
      second.page.evaluate(() =>
        window.sliced.includes(1024 * 1024)
          ? true
          : JSON.stringify(window.sliced),
      ),
    "the first part went through the owner",
  );
  await first.page.close();
  await release(second.page);
  const added = await second.page.evaluate(() => window.added);
  assert.equal(added.error, undefined, `the addition ended: ${added.error}`);
  const sliced = await second.page.evaluate(() => window.sliced);
  assert.equal(
    sliced.filter((start) => start === 0).length,
    2,
    `it began again from the Blob: ${sliced}`,
  );
  const got = await opened(second.page, space, added.task);
  assert.equal(got.state, "here");
  assert.equal(got.size, size);
  assert.deepEqual(got.digest, await digestOf(bytesOf(size)));
  assert.deepEqual(second.errors, []);
  await context.close();
});

test("a Blob added by a hidden tab whose owner closes begins again only once the tab is shown", async () => {
  const context = await env.browser.newContext();
  const first = await tab(context);
  const second = await tab(context);
  const space = await newSpace(first.page);
  const size = 2 * PART + 10;
  await startGatedAdd(second.page, space, size);
  await eventually(
    () =>
      second.page.evaluate(() =>
        window.sliced.includes(1024 * 1024)
          ? true
          : JSON.stringify(window.sliced),
      ),
    "the first part went through the owner",
  );
  await hide(second.page);
  await first.page.close();
  await release(second.page);
  // While hidden, the addition does not begin again: no part is read from
  // the start of the Blob a second time.
  await new Promise((resolve) => setTimeout(resolve, 1500));
  const hidden = await second.page.evaluate(() => window.sliced);
  assert.equal(
    hidden.filter((start) => start === 0).length,
    1,
    `nothing began again while hidden: ${hidden}`,
  );
  await show(second.page);
  const added = await second.page.evaluate(() => window.added);
  assert.equal(added.error, undefined, `the addition ended: ${added.error}`);
  const got = await opened(second.page, space, added.task);
  assert.equal(got.state, "here");
  assert.deepEqual(got.digest, await digestOf(bytesOf(size)));
  await context.close();
});

test("a save whose owner closes after its first chunk ends with unavailable, and a second save writes the file whole", async () => {
  const context = await env.browser.newContext();
  const first = await tab(context);
  const second = await tab(context);
  const size = 3 * PART;
  const { space, task } = await addAndWrite(first.page, size);
  await second.page.evaluate(
    async ({ space, task }) => {
      const project = await window.db.spaces.get(space);
      const read = await project.get(window.model.tasks, task);
      window.file = read.original;
      let open;
      window.gate = new Promise((resolve) => {
        open = resolve;
      });
      window.open = open;
      window.chunks = 0;
      window.aborted = false;
      const sink = new WritableStream({
        write: async () => {
          window.chunks += 1;
          await window.gate;
        },
        abort: () => {
          window.aborted = true;
        },
      });
      window.saved = project.files.save(window.file, sink).then(
        () => "saved",
        (error) => error.code ?? String(error),
      );
    },
    { space, task },
  );
  await eventually(
    () =>
      second.page.evaluate(() =>
        window.chunks > 0 ? true : String(window.chunks),
      ),
    "the first chunk reached the sink",
  );
  await first.page.close();
  await release(second.page);
  assert.equal(await second.page.evaluate(() => window.saved), "unavailable");
  assert.equal(await second.page.evaluate(() => window.aborted), true);
  const again = await second.page.evaluate(async (space) => {
    const project = await window.db.spaces.get(space);
    const parts = [];
    await project.files.save(
      window.file,
      new WritableStream({ write: (chunk) => void parts.push(chunk) }),
    );
    const bytes = new Uint8Array(await new Blob(parts).arrayBuffer());
    return Array.from(
      new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)),
    );
  }, space);
  assert.deepEqual(again, await digestOf(bytesOf(size)));
  await context.close();
});

test("a tab that added a file, was hidden and lost the database to another tab writes the file afterwards", async () => {
  const context = await env.browser.newContext();
  const first = await tab(context);
  const second = await tab(context);
  const space = await newSpace(first.page);
  const size = 150_000;
  // The first tab owns the database and adds a file, as a phone's file
  // picker returns one, but writes it only later.
  await first.page.evaluate(
    async ({ space, size, BYTES_OF }) => {
      const bytesOf = new Function(`return ${BYTES_OF}`)();
      const project = await window.db.spaces.get(space);
      window.picked = await project.files.add(new Blob([bytesOf(size)]));
    },
    { space, size, BYTES_OF },
  );
  // It is hidden, so it gives the database up, and the second tab takes
  // it over with a call of its own.
  await hide(first.page);
  await newSpace(second.page);
  await show(first.page);
  const written = await first.page.evaluate(async (space) => {
    const project = await window.db.spaces.get(space);
    try {
      const { ids } = await project.create(window.model.tasks, {
        title: "picked",
        status: "open",
        priority: 1,
        original: window.picked,
      });
      return { task: ids[0] };
    } catch (error) {
      return { error: error.code ?? String(error) };
    }
  }, space);
  assert.equal(
    written.error,
    undefined,
    `the write went through: ${written.error}`,
  );
  const got = await opened(second.page, space, written.task);
  assert.equal(got.state, "here");
  assert.deepEqual(got.digest, await digestOf(bytesOf(size)));
  await context.close();
});
