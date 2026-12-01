// nc.deleteDatabase with `core: tauri()` (NOC-531): the request goes to
// tauri-plugin-nocentraldb's command `delete_database` as raw bytes, the
// bridge's `deleteDatabase` request, and the plugin answers it at once, in
// the command's own answer. Against a fake IPC that answers like the
// plugin; the plugin's command runs in its own tests.
import { expect, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { nc } from "../src/index.ts";
import { nativeCore } from "../src/nativeStart.ts";
import { type Ipc, tauriCore, tauriDelete } from "../src/tauri/core.ts";

/** An IPC whose `delete_database` answers `answer`, recording what it was sent. */
const fakePlugin = (answer: object = { id: 1, ok: null }) => {
  const sent: { command: string; body: unknown }[] = [];
  const ipc: Ipc = {
    async invoke(command, body) {
      sent.push({ command, body: decode(body) });
      return encode(answer).buffer;
    },
    channel: () => "__CHANNEL__:1",
  };
  return { ipc, sent };
};

const core = (ipc: Ipc) => nativeCore(() => tauriCore(ipc), tauriDelete(ipc));

test("the delete goes to the plugin's delete_database command as the bridge's request", async () => {
  const plugin = fakePlugin();
  await nc.deleteDatabase({ name: "notes", core: core(plugin.ipc) });
  expect(plugin.sent).toEqual([
    {
      command: "plugin:nocentraldb|delete_database",
      body: {
        id: 1,
        call: "deleteDatabase",
        args: { name: "notes", discardUnconfirmed: false },
      },
    },
  ]);
});

test("the plugin's refusal reaches the app with its code", async () => {
  const plugin = fakePlugin({
    id: 1,
    error: { code: "invalidValue", message: "the database is open" },
  });
  const refused = nc.deleteDatabase({
    name: "notes",
    discardUnconfirmed: true,
    core: core(plugin.ipc),
  });
  await expect(refused).rejects.toMatchObject({
    code: "invalidValue",
    message: "the database is open",
  });
  expect(plugin.sent[0]?.body).toMatchObject({
    args: { discardUnconfirmed: true },
  });
});

test("a name that breaks the browser's rule never reaches the plugin", async () => {
  const plugin = fakePlugin();
  await expect(
    nc.deleteDatabase({ name: "../up", core: core(plugin.ipc) }),
  ).rejects.toMatchObject({ code: "invalidValue" });
  expect(plugin.sent).toEqual([]);
});

test("a core no native core of the SDK made is refused", async () => {
  await expect(
    nc.deleteDatabase({
      name: "notes",
      core: Object.freeze({}) as Parameters<
        typeof nc.deleteDatabase
      >[0]["core"],
    }),
  ).rejects.toMatchObject({ code: "invalidValue" });
});
