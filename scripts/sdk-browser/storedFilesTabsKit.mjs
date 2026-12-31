// Shared helpers of the tests of stored files on OPFS across the tabs of
// one origin (storedFilesTabs.e2e.test.mjs, storedFilesTabsRelay.e2e.test.mjs):
// the page server and the browser, the test lock with a stored file, a tab
// with the database open, and files added, opened and compared by digest.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
import { launch } from "./engine.mjs";
import { startServer } from "./server.mjs";

/** The page server and the browser of the running test file. */
export const env = { server: undefined, browser: undefined };

/** Starts the page server and the browser before the file's tests, and stops them after. */
export const setUp = () => {
  before(async () => {
    if (process.env.SDK_BROWSER_PREBUILT === "1") prebuilt();
    else build();
    env.server = await startServer({ port: 0 });
    env.browser = await launch();
  });
  after(async () => {
    await env.browser?.close();
    await env.server?.close();
  });
};

/** The test lock with `tasks.original` and `tasks.thumb`, stored files. */
export const lock = (() => {
  const parsed = JSON.parse(readFileSync(LOCK, "utf8"));
  for (const field of ["original", "thumb"]) {
    parsed.collections.tasks.fields[field] = {
      rule: 1,
      since: 1,
      type: "ncdb/file",
    };
  }
  return parsed;
})();

/** The test lock's tasks with their stored files, as an app declares them. */
export const MODEL = `nc.model({
  tasks: nc.collection(
    {
      title: nc.string(),
      status: nc.oneOf(["open", "done"]),
      priority: nc.int(),
      estimate: nc.float(),
      urgent: nc.boolean(),
      tags: nc.set(nc.string()),
      original: nc.file(),
      thumb: nc.file(),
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

/**
 * A page of `context` with the package loaded and the database `name`
 * opened as `window.db`. With `relayed`, the database syncs through the
 * relay URL the test gives with `giveRelay(page, url)`, or at once when
 * `relayed` is that URL. `options` go to `nc.open` as well, such as a
 * `fileCacheLimit`.
 */
export const tab = async (
  context,
  name = "files",
  relayed = undefined,
  options = {},
) => {
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error));
  await page.goto(`${env.server.url}/`);
  await page.waitForFunction(() => window.ready === true);
  await page.evaluate(
    async ({ lock, MODEL, name, relayed, options }) => {
      const { nc } = window;
      window.model = new Function("nc", `return ${MODEL}`)(nc);
      window.relayUrl = new Promise((resolve) => {
        window.giveRelay = resolve;
      });
      if (typeof relayed === "string") window.giveRelay(relayed);
      window.db = await nc.open({
        model: window.model,
        lock,
        name,
        ...(relayed ? { relay: () => window.relayUrl } : {}),
        ...options,
      });
    },
    { lock, MODEL, name, relayed, options },
  );
  return { page, errors };
};

/** The bytes of a file of `size` bytes, the same in Node and in the page. */
export const bytesOf = (size) => {
  const bytes = new Uint8Array(size);
  for (let i = 0; i < size; i += 1) bytes[i] = (i * 7 + 3) % 251;
  return bytes;
};

/** The same, as a function the page evaluates. */
export const BYTES_OF = `(size) => {
  const bytes = new Uint8Array(size);
  for (let i = 0; i < size; i += 1) bytes[i] = (i * 7 + 3) % 251;
  return bytes;
}`;

/** Adds a Blob of `size` bytes in a new space, sets it on a task, and answers { space, task, file }. */
export const addAndWrite = (page, size) =>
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
export const opened = (page, space, task) =>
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
export const digestOf = async (bytes) =>
  Array.from(
    new Uint8Array(await globalThis.crypto.subtle.digest("SHA-256", bytes)),
  );

/** Waits until `check` holds, polling; fails with what it last answered. */
export const eventually = async (check, what) => {
  const start = Date.now();
  for (;;) {
    const got = await check();
    if (got === true) return;
    if (Date.now() - start > 20000) assert.fail(`${what}: ${got}`);
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
};

/** Hides `page` as switching away from it does: its visibilityState reads "hidden", and visibilitychange fires. */
export const hide = (page) =>
  page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "hidden",
    });
    document.dispatchEvent(new Event("visibilitychange"));
  });

/** Shows `page` again. */
export const show = (page) =>
  page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "visible",
    });
    document.dispatchEvent(new Event("visibilitychange"));
  });

// The SDK adds a Blob in parts of 1 MiB (packages/sdk/src/files.ts).
export const PART = 1024 * 1024;
