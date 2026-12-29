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
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
import { launch } from "./engine.mjs";
import { startServer } from "./server.mjs";

let server;
let browser;

before(async () => {
  if (process.env.SDK_BROWSER_PREBUILT === "1") prebuilt();
  else build();
  server = await startServer({ port: 0 });
  browser = await launch();
});

after(async () => {
  await browser?.close();
  await server?.close();
});

/** The test lock with `tasks.original`, a stored file. */
const lock = (() => {
  const parsed = JSON.parse(readFileSync(LOCK, "utf8"));
  parsed.collections.tasks.fields.original = {
    rule: 1,
    since: 1,
    type: "ncdb/file",
  };
  return parsed;
})();

/** The test lock's tasks with their stored file, as an app declares them. */
const MODEL = `nc.model({
  tasks: nc.collection(
    {
      title: nc.string(),
      status: nc.oneOf(["open", "done"]),
      priority: nc.int(),
      estimate: nc.float(),
      urgent: nc.boolean(),
      tags: nc.set(nc.string()),
      original: nc.file(),
    },
    {
      indexes: {
        byPriority: nc.index(["priority"]),
        byStatusPriority: nc.index(["status", "priority"], { equal: 1 }),
        open: nc.index(["status", "priority"], { equal: 1, scope: "space" }),
      },
    },
  ),
})`;

/** A page of `context` with the package loaded and the database `name` opened as `window.db`. */
const tab = async (context, name = "files") => {
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error));
  await page.goto(`${server.url}/`);
  await page.waitForFunction(() => window.ready === true);
  await page.evaluate(
    async ({ lock, MODEL, name }) => {
      const { nc } = window;
      window.model = new Function("nc", `return ${MODEL}`)(nc);
      window.db = await nc.open({ model: window.model, lock, name });
    },
    { lock, MODEL, name },
  );
  return { page, errors };
};

/** The bytes of a file of `size` bytes, the same in Node and in the page. */
const bytesOf = (size) => {
  const bytes = new Uint8Array(size);
  for (let i = 0; i < size; i += 1) bytes[i] = (i * 7 + 3) % 251;
  return bytes;
};

/** The same, as a function the page evaluates. */
const BYTES_OF = `(size) => {
  const bytes = new Uint8Array(size);
  for (let i = 0; i < size; i += 1) bytes[i] = (i * 7 + 3) % 251;
  return bytes;
}`;

/** Adds a Blob of `size` bytes in a new space, sets it on a task, and answers { space, task, file }. */
const addAndWrite = (page, size) =>
  page.evaluate(
    async ({ size, BYTES_OF }) => {
      const bytesOf = new Function(`return ${BYTES_OF}`)();
      const space = await window.db.spaces.create();
      const file = await space.files.add(new Blob([bytesOf(size)]), {
        type: "image/jpeg",
      });
      const { ids } = await space.create(window.model.tasks, {
        title: "board",
        status: "open",
        priority: 1,
        original: file,
      });
      return { space: space.id, task: ids[0], file: file.id };
    },
    { size, BYTES_OF },
  );

/** The state and bytes of the task's file, as `page` opens it: { state, size, digest }. */
const opened = (page, space, task) =>
  page.evaluate(
    async ({ space, task }) => {
      const project = await window.db.spaces.get(space);
      const read = await project.get(window.model.tasks, task);
      const opened = await project.files.open(read.original);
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
    { space, task },
  );

/** The SHA-256 digest of `bytes`, as `opened` reports it. */
const digestOf = async (bytes) =>
  Array.from(
    new Uint8Array(await globalThis.crypto.subtle.digest("SHA-256", bytes)),
  );

test("a file one tab adds and writes, another tab opens with the same bytes", async () => {
  const context = await browser.newContext();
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

/** Waits until `check` holds, polling; fails with what it last answered. */
const eventually = async (check, what) => {
  const start = Date.now();
  for (;;) {
    const got = await check();
    if (got === true) return;
    if (Date.now() - start > 20000) assert.fail(`${what}: ${got}`);
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
};

/** Hides `page` as switching away from it does: its visibilityState reads "hidden", and visibilitychange fires. */
const hide = (page) =>
  page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "hidden",
    });
    document.dispatchEvent(new Event("visibilitychange"));
  });

/** Shows `page` again. */
const show = (page) =>
  page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "visible",
    });
    document.dispatchEvent(new Event("visibilitychange"));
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
  const context = await browser.newContext();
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

// The SDK adds a Blob in parts of 1 MiB (packages/sdk/src/files.ts).
const PART = 1024 * 1024;

test("a Blob whose owner closes after its first part is added whole by the tab that takes over", async () => {
  const context = await browser.newContext();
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
  const context = await browser.newContext();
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
  const context = await browser.newContext();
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
  const context = await browser.newContext();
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
