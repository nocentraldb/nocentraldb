// The page's side of tauri-plugin-nocentraldb (RFC 0020, "Calls, events
// and subscriptions over Tauri's IPC"): the bridge's requests go to the
// plugin's commands as raw bytes, and its answers and events come back
// through one channel per session, in the core's order. Internal: the
// subpath's entry exports only `tauri()`.

import { decode, encode } from "../cbor.ts";
import type { Core } from "../connect.ts";
import { NcError } from "../error.ts";
import * as texts from "../texts.ts";
import { VERSION } from "./version.ts";

/** Tauri's IPC as the core uses it; a test passes a fake. */
export interface Ipc {
  /** Invokes `command` with `body` as raw bytes and `headers`. */
  invoke(
    command: string,
    body: Uint8Array,
    headers: Record<string, string>,
  ): Promise<unknown>;
  /** A channel whose messages, raw bytes, go to `received`; answers the id its header carries. */
  channel(received: (message: Uint8Array) => void): string;
}

/** The page's events the hooks run on, as the core reads them; a test passes a fake. */
export interface Page {
  on(type: "hidden" | "pagehide", listener: () => void): void;
}

const OPEN = "plugin:nocentraldb|open";
const DELETE = "plugin:nocentraldb|delete_database";
const CALL = "plugin:nocentraldb|call";

/** The page of a browser document: `visibilitychange` to hidden and `pagehide`. */
export const documentPage = (): Page => ({
  on(type, listener) {
    const scope = globalThis as {
      document?: {
        visibilityState: string;
        addEventListener(type: string, listener: () => void): void;
      };
      addEventListener?(type: string, listener: () => void): void;
    };
    if (type === "pagehide") {
      scope.addEventListener?.("pagehide", listener);
      return;
    }
    scope.document?.addEventListener("visibilitychange", () => {
      if (scope.document?.visibilityState === "hidden") listener();
    });
  },
});

/** An error the plugin gave as text, as the SDK's error. */
const refused = (error: unknown): NcError =>
  error instanceof NcError ? error : new NcError("invalidValue", String(error));

/** Sends the bridge's `deleteDatabase` request to the plugin, which answers it in the command's answer (NOC-531). */
export const tauriDelete =
  (ipc: Ipc) =>
  async (request: Uint8Array): Promise<Uint8Array> => {
    try {
      return new Uint8Array(
        (await ipc.invoke(DELETE, request, {})) as ArrayBuffer,
      );
    } catch (error) {
      throw refused(error);
    }
  };

/** A core of the app's Rust process, reached through `ipc` (RFC 0020). */
export const tauriCore = (ipc: Ipc, page: Page = documentPage()): Core => {
  const waiting = new Map<
    unknown,
    { resolve: (answer: Uint8Array) => void; reject: (error: unknown) => void }
  >();
  const hooks = new Set<() => Promise<unknown>>();
  const held: Uint8Array[] = [];
  let listener: ((event: Uint8Array) => void) | undefined;
  let opening: Promise<number> | undefined;
  let seq = 0;
  let ended = false;

  const runHooks = () => Promise.allSettled([...hooks].map((hook) => hook()));

  /** Sends `body` as the session's next call, with `headers` beside its number. */
  const send = (body: Uint8Array, headers: Record<string, string> = {}) => {
    seq += 1;
    const number = seq;
    const session = opening;
    if (session === undefined) {
      return Promise.reject(new NcError("closed", texts.DATABASE_CLOSED));
    }
    return session.then((handle) =>
      ipc.invoke(CALL, body, {
        "ncdb-session": String(handle),
        "ncdb-seq": String(number),
        ...headers,
      }),
    );
  };

  const received = (bytes: Uint8Array) => {
    const message = decode(bytes) as {
      id?: unknown;
      event?: unknown;
      closing?: unknown;
    };
    if (typeof message.event === "string") {
      if (message.event === "closing") {
        // The window closes or the app quits: the hooks write what they
        // hold, and the plugin lets the window go once that is answered.
        void runHooks().then(() =>
          send(new Uint8Array(), {
            "ncdb-flushed": String(message.closing),
          }).catch(() => {}),
        );
        return;
      }
      if (listener) listener(bytes);
      else held.push(bytes);
      return;
    }
    const answer = waiting.get(message.id);
    if (answer) {
      waiting.delete(message.id);
      answer.resolve(bytes);
    }
  };
  const channel = ipc.channel(received);
  page.on("hidden", () => void runHooks());
  page.on("pagehide", () => void runHooks());

  return {
    call(request) {
      if (ended)
        return Promise.reject(new NcError("closed", texts.DATABASE_CLOSED));
      const asked = decode(request) as {
        id: number;
        call: string;
        args: Record<string, unknown>;
      };
      return new Promise<Uint8Array>((resolve, reject) => {
        waiting.set(asked.id, { resolve, reject });
        const fail = (error: unknown) => {
          waiting.delete(asked.id);
          reject(refused(error));
        };
        if (opening === undefined && asked.call === "open") {
          const body = encode({
            ...asked,
            args: { ...asked.args, version: VERSION },
          });
          opening = ipc
            .invoke(OPEN, body, { "ncdb-channel": channel })
            .then((handle) => handle as number);
          opening.catch(fail);
          return;
        }
        send(request).catch(fail);
      });
    },
    terminate() {
      if (ended) return;
      ended = true;
      for (const answer of waiting.values()) {
        answer.reject(new NcError("closed", texts.DATABASE_CLOSED));
      }
      waiting.clear();
      opening
        ?.then((handle) =>
          ipc.invoke(CALL, new Uint8Array(), {
            "ncdb-session": String(handle),
            "ncdb-end": "1",
          }),
        )
        .catch(() => {});
    },
    listen(next) {
      listener = next;
      for (const event of held.splice(0)) next(event);
    },
    onHide(hook) {
      hooks.add(hook);
      return () => hooks.delete(hook);
    },
  };
};
