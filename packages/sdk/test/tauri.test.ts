// @nocentraldb/sdk/tauri (RFC 0020, "In the page" and "Calls, events and
// subscriptions over Tauri's IPC"): nc.open with `core: tauri()` reaches
// tauri-plugin-nocentraldb through Tauri's IPC, as raw bytes, with one
// channel per session for the answers and the events. Against a fake IPC
// that answers like the plugin; the plugin itself runs in a real Tauri app
// in CI (crates/tauri-plugin-nocentraldb/tests/app).
import { expect, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { nc } from "../src/index.ts";
import { nativeCore } from "../src/nativeStart.ts";
import { type Ipc, type Page, tauriCore } from "../src/tauri/core.ts";
import { VERSION } from "../src/tauri/version.ts";

/** A model the lock check does not read, so the fake answers decide. */
const model = {};
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

type Sent = {
  command: string;
  body: Record<string, unknown> | null;
  headers: Record<string, string>;
};

/** An IPC that answers like the plugin: `open` gives handle 7, and each request's answer comes through the channel, after the IPC call returns. */
const fakePlugin = (refuse?: string) => {
  const sent: Sent[] = [];
  let toPage: ((message: Uint8Array) => void) | undefined;
  const answer = (message: Record<string, unknown>) =>
    setTimeout(() => toPage?.(encode(message)), 0);
  const ipc: Ipc = {
    async invoke(command, body, headers) {
      const request =
        body.length === 0
          ? null
          : (decode(body) as { id: number; call: string });
      sent.push({ command, body: request, headers });
      if (command.endsWith("|open")) {
        if (refuse !== undefined) throw refuse;
        answer({
          id: request?.id,
          ok: {
            sync: { connection: "none" },
            durability: { storage: "persistent", unconfirmed: 0 },
            view: { rebuild: null },
          },
        });
        return 7;
      }
      if (request !== null) {
        answer({
          id: request.id,
          ok: request.call === "spaces.list" ? [] : null,
        });
      }
      return null;
    },
    channel(received) {
      toPage = received;
      return "__CHANNEL__:42";
    },
  };
  return {
    ipc,
    sent,
    toPage: (m: Record<string, unknown>) => toPage?.(encode(m)),
  };
};

/** A page whose hidden and pagehide events the test fires. */
const fakePage = () => {
  const listeners: Record<string, (() => void)[]> = {};
  const page: Page = {
    on(type, listener) {
      listeners[type] = [...(listeners[type] ?? []), listener];
    },
  };
  return {
    page,
    fire: (type: string) => {
      for (const listener of listeners[type] ?? []) listener();
    },
  };
};

const open = (ipc: Ipc, page = fakePage().page) =>
  nc.open({
    model,
    lock,
    name: "notes",
    core: nativeCore(() => tauriCore(ipc, page)),
  } as Parameters<typeof nc.open>[0]);

test("open goes to the plugin's open command with the SDK's version and the session's channel", async () => {
  const plugin = fakePlugin();
  await open(plugin.ipc);
  const [first] = plugin.sent;
  expect(first?.command).toBe("plugin:nocentraldb|open");
  expect(first?.headers).toEqual({ "ncdb-channel": "__CHANNEL__:42" });
  const args = first?.body?.args as Record<string, unknown>;
  expect(args.version).toBe(VERSION);
  expect(args.name).toBe("notes");
});

test("later calls go to the call command with the session's handle, numbered in the page's order", async () => {
  const plugin = fakePlugin();
  const db = await open(plugin.ipc);
  await Promise.all([db.spaces.list(), db.spaces.list()]);
  const calls = plugin.sent.filter(
    (s) => s.command === "plugin:nocentraldb|call",
  );
  expect(calls.map((c) => c.headers["ncdb-seq"])).toEqual(
    calls.map((_, i) => String(i + 1)),
  );
  expect(calls.every((c) => c.headers["ncdb-session"] === "7")).toBe(true);
  expect(calls.map((c) => c.body?.call)).toContain("spaces.list");
});

test("a refusal of the plugin rejects nc.open with its text", async () => {
  const plugin = fakePlugin(
    "tauri-plugin-nocentraldb answers only the app's own pages",
  );
  await expect(open(plugin.ipc)).rejects.toMatchObject({
    code: "invalidValue",
    message: expect.stringContaining("the app's own pages"),
  });
});

test("an event that arrives before the SDK listens is held, and the answers never reach the listener", async () => {
  const plugin = fakePlugin();
  const core = tauriCore(plugin.ipc, fakePage().page);
  const answer = core.call(
    encode({ id: 1, call: "open", args: { lock: "{}" } }),
  );
  plugin.toPage({ event: "sync", status: { connection: "offline" } });
  await answer;
  const heard: unknown[] = [];
  core.listen((event) => heard.push(decode(event)));
  expect(heard).toEqual([{ event: "sync", status: { connection: "offline" } }]);
});

test("a closing window runs the hide hooks and then tells the plugin, after their calls", async () => {
  const plugin = fakePlugin();
  const core = tauriCore(plugin.ipc, fakePage().page);
  await core.call(encode({ id: 1, call: "open", args: { lock: "{}" } }));
  let wrote = false;
  core.onHide?.(async () => {
    await core.call(encode({ id: 2, call: "richText.write", args: {} }));
    wrote = true;
  });
  plugin.toPage({ event: "closing", closing: 3 });
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(wrote).toBe(true);
  const last = plugin.sent.at(-1);
  expect(last?.headers["ncdb-flushed"]).toBe("3");
  expect(last?.headers["ncdb-seq"]).toBe("2");
});

test("the hide hooks also run when the page turns hidden or goes away", async () => {
  const plugin = fakePlugin();
  const { page, fire } = fakePage();
  const core = tauriCore(plugin.ipc, page);
  let runs = 0;
  core.onHide?.(async () => {
    runs += 1;
  });
  fire("hidden");
  fire("pagehide");
  expect(runs).toBe(2);
});

test("close ends the page's session in the plugin", async () => {
  const plugin = fakePlugin();
  const db = await open(plugin.ipc);
  await db.close();
  await new Promise((resolve) => setTimeout(resolve, 0));
  const last = plugin.sent.at(-1);
  expect(last?.headers).toMatchObject({ "ncdb-session": "7", "ncdb-end": "1" });
});

test("nc.open refuses a core that no native core gave", async () => {
  await expect(
    nc.open({ model, lock, core: {} } as unknown as Parameters<
      typeof nc.open
    >[0]),
  ).rejects.toMatchObject({ code: "invalidValue" });
});

test("nc.open checks the lock in the page before the native core starts", async () => {
  let started = false;
  const core = nativeCore(() => {
    started = true;
    return tauriCore(fakePlugin().ipc, fakePage().page);
  });
  const described = nc.model({ tasks: nc.collection({ title: nc.string() }) });
  await expect(
    nc.open({ model: described, lock, core } as Parameters<typeof nc.open>[0]),
  ).rejects.toMatchObject({ code: "lockOutOfDate" });
  expect(started).toBe(false);
});
