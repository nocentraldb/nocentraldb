// The test app's page (RFC 0020, "Testing on Linux, macOS and Windows",
// layer 2): the SDK through `core: tauri()`, in the platform's real
// WebView, against the plugin in the app's Rust process. Five pages run
// in turn, by their query:
//
// - `main`: opens the database, writes and reads a task, follows a query,
//   reads a page of 1,000 tasks and times it, then opens a second window
//   on the same database and waits for its write; then it writes once more
//   on pagehide and navigates away;
// - `second`, in a second window: reads the first task and writes one;
// - `after`, in the main window after the navigation: opens the database
//   again, reports whether the pagehide write left the page, and goes on to
//   the next phase;
// - `rich`, in the main window: a rich-text paragraph typed 50 ms before a
//   reload is there after it (richText.ts);
// - `files`, in the main window: a stored file is added, written, opened,
//   kept, and read again after the database opens again (storedFiles.ts).
//
// Each step reports a line to the app (`report`), and the last one ends the
// process (`finish`).

import { nc } from "@nocentraldb/sdk";
import { tauri } from "@nocentraldb/sdk/tauri";
import { invoke } from "@tauri-apps/api/core";
import lock from "../../../../nocentraldb/tests/model/model.lock.json";
import { model } from "../../../../nocentraldb/tests/model/model.ts";
import { richText } from "./richText.ts";
import { storedFiles } from "./storedFiles.ts";

const query = new URLSearchParams(location.search);
const phase = query.get("phase") ?? "main";
let failed = false;

const report = (line: string) =>
  invoke("report", { line: `${phase}: ${line}` });

const check = async (step: string, ok: boolean, detail = "") => {
  if (!ok) failed = true;
  await report(`${ok ? "ok" : "FAIL"} ${step}${detail ? ` (${detail})` : ""}`);
};

const finish = async () => {
  document.querySelector("#state")!.textContent = failed ? "failed" : "done";
  await invoke("finish", { ok: !failed });
};

const open = () => nc.open({ model, lock, name: "e2e", core: tauri() });

/** Waits until `ready` holds, up to `ms`. */
const until = async (ready: () => boolean, ms = 10_000) => {
  const start = Date.now();
  while (!ready()) {
    if (Date.now() - start > ms) return false;
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  return true;
};

const titles = async (db: Awaited<ReturnType<typeof open>>) => {
  const page = await db.find(
    model.tasks.indexes.byStatusPriority.where("open").take(100),
  );
  return page.items.map((task) => task.title);
};

const main = async () => {
  const db = await open();
  await check("open", true);
  const space = await db.spaces.create();
  const { ids } = await space.create(model.tasks, {
    title: "first",
    status: "open",
    priority: 1,
  });
  const first = await space.get(model.tasks, ids[0]!);
  await check("write and read", first?.title === "first");

  let seen: string[] = [];
  db.subscribe(model.tasks.indexes.byPriority.take(10), (page) => {
    seen = page.items.map((task) => task.title);
  });
  await check("subscribe", await until(() => seen.includes("first")));

  await space.write((tx) => {
    for (let i = 0; i < 1000; i += 1) {
      tx.create(model.tasks, {
        title: `bulk ${i}`,
        status: "done",
        priority: 1000 + i,
      });
    }
  });
  const start = performance.now();
  const bulk = await db.find(model.tasks.indexes.byPriority.take(1000));
  const ms = Math.round(performance.now() - start);
  await check("a page of 1,000 tasks", bulk.items.length === 1000, `${ms} ms`);

  await invoke("open_window", {
    label: "second",
    query: `phase=second&space=${space.id}&id=${ids[0]}`,
  });
  await check(
    "a second window shares the database",
    await until(() => seen.includes("from second"), 20_000),
  );

  // A write sent on pagehide: whether it leaves the page is measured, and
  // whether any IPC request from pagehide reaches the app's Rust side,
  // which prints this line when it does.
  addEventListener("pagehide", () => {
    void invoke("report", {
      line: "main: measured: an IPC request sent on pagehide reached Rust",
    });
    void space.create(model.tasks, {
      title: "pagehide",
      status: "open",
      priority: 2,
    });
  });
  location.href = `index.html?phase=after`;
};

const second = async () => {
  const db = await open();
  const space = await db.spaces.get(query.get("space")!);
  const first = await space.get(model.tasks, query.get("id")!);
  await check("reads the first window's write", first?.title === "first");
  await space.create(model.tasks, {
    title: "from second",
    status: "open",
    priority: 3,
  });
  await check("writes", true);
};

const after = async () => {
  const db = await open();
  // The old page's last write may still be on its way: the plugin answers
  // it for 1 s after the navigation began.
  await new Promise((resolve) => setTimeout(resolve, 1500));
  const all = await titles(db);
  await check(
    "the database opens again after the navigation",
    all.includes("first") && all.includes("from second"),
  );
  await report(
    `measured: a write sent on pagehide ${all.includes("pagehide") ? "was" : "was not"} committed`,
  );
  await db.close();
  await check("close", true);
  location.href = "index.html?phase=rich";
};

const rich = async () => {
  if (await richText(check)) location.href = "index.html?phase=files";
};

const files = async () => {
  if (await storedFiles(check)) await finish();
};

const run = { main, second, after, rich, files }[phase] ?? main;
run().catch(async (error) => {
  const code = (error as { code?: string }).code ?? "";
  await check("no error", false, `${code}: ${String(error)}`);
  await finish();
});
