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
import { engineFrom, launch } from "./engine.mjs";
import { startRelay } from "./relay.mjs";
import { startProxy } from "./relayProxy.mjs";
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

/**
 * A page of `context` with the package loaded and the database `name`
 * opened as `window.db`. With `relayed`, the database syncs through the
 * relay URL the test gives with `giveRelay(page, url)`, or at once when
 * `relayed` is that URL.
 */
const tab = async (context, name = "files", relayed = undefined) => {
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error));
  await page.goto(`${server.url}/`);
  await page.waitForFunction(() => window.ready === true);
  await page.evaluate(
    async ({ lock, MODEL, name, relayed }) => {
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
      });
    },
    { lock, MODEL, name, relayed },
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

/**
 * Two tabs of one origin that add files, and a reader in another browser
 * context, all syncing through the local relay behind `proxy`; the reader
 * is a writer of a space the adders created. Answers { adders, reader,
 * space, relay, close }.
 */
const relayed = async (proxy, readers = 1) => {
  const adding = await browser.newContext();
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
  const reading = await browser.newContext();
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
