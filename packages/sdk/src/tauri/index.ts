// @nocentraldb/sdk/tauri (RFC 0020, "The packages"; NOC-669, Q1): the
// core in a Tauri app's Rust process, for `nc.open({ ..., core: tauri() })`.
// It needs tauri-plugin-nocentraldb in the app and `@tauri-apps/api`, an
// optional peer dependency of the SDK; an app that never imports this
// subpath ships none of it.

import { Channel, invoke } from "@tauri-apps/api/core";
import type { NativeCore } from "../native.ts";
import { nativeCore } from "../nativeStart.ts";
import { type Ipc, tauriCore, tauriDelete } from "./core.ts";

export type { NativeCore };

/** Tauri's own IPC. */
const tauriIpc = (): Ipc => ({
  invoke: (command, body, headers) => invoke(command, body, { headers }),
  channel(received) {
    const channel = new Channel<ArrayBuffer>();
    channel.onmessage = (message) => received(new Uint8Array(message));
    return channel.toJSON();
  },
});

/** The core in the app's Rust process, which tauri-plugin-nocentraldb runs: `nc.open({ model, lock, relay, core: tauri() })` keeps the database natively, on SQLite and the platform keystore, and the WebView stores nothing (RFC 0020, "Opening a database"); `nc.deleteDatabase({ name, core: tauri() })` deletes one there (NOC-531). */
export const tauri = (): NativeCore => {
  const ipc = tauriIpc();
  return nativeCore(() => tauriCore(ipc), tauriDelete(ipc));
};
