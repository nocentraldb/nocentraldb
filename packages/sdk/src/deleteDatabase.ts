// `nc.deleteDatabase` (RFC 0009, "Deleting a database"; NOC-531): deletes
// a closed database with its keys. In a browser it runs in a worker of its
// own, while it holds the Web Lock `nocentraldb/<name>` that the tab
// owning the database holds (tabs.ts), so no tab takes the database while
// it is deleted; a database a tab owns, this one included, is refused
// before any worker starts. The core refuses a database that reached a
// relay and holds changes no relay confirmed, unless the app discards
// them. Once the core deleted it, the SDK forgets its record that this
// browser opened it (storageLost.ts), so the next open is a first one. With
// a native core, such as `tauri()`, the core of the app's process deletes
// it, and refuses one open in any window of the app. Internal:
// `nc.deleteDatabase` reaches it.

import { decode, encode } from "./cbor.ts";
import type { Core } from "./connect.ts";
import { NcError } from "./error.ts";
import { browserMarkers } from "./markers.ts";
import type { NativeCore } from "./native.ts";
import { deleterOf } from "./nativeStart.ts";
import type { Markers } from "./storageLost.ts";
import * as texts from "./texts.ts";
import { startWorker } from "./workerHost.ts";

/** The options of `nc.deleteDatabase`. */
export interface DeleteOptions {
  /** Which database: 1 to 64 of a–z, 0–9, `-` and `_`, as `nc.open` names it. */
  name: string;
  /** Deletes the database even when it reached a relay and holds changes no relay confirmed, which exist only on this device and are lost. */
  discardUnconfirmed?: boolean;
  /** The native core the database lives in, `tauri()` from `@nocentraldb/sdk/tauri`, as `nc.open` was given it. */
  core?: NativeCore;
}

/** What deleting reaches: the Web Locks of the origin, a worker, and the records of the databases this browser opened. Internal; a test passes fakes. */
export interface Platform {
  locks?: {
    request(
      name: string,
      options: { ifAvailable: boolean },
      callback: (lock: unknown) => Promise<void> | void,
    ): Promise<unknown>;
  };
  startWorker(): Core;
  markers?: Markers;
}

/** The rule RFC 0006 sets for a browser database's name ("The browser"). */
const NAME = /^[a-z0-9_-]{1,64}$/;

/** The bridge's request that deletes the database `name`. */
const deleteRequest = (options: DeleteOptions) =>
  encode({
    id: 1,
    call: "deleteDatabase",
    args: {
      name: options.name,
      discardUnconfirmed: options.discardUnconfirmed === true,
    },
  });

/** Throws the core's refusal in `answer`, as the SDK's error. */
const refusedIn = (answer: Uint8Array) => {
  const { error } = decode(answer) as {
    error?: { code: string; message: string; ids?: string[] };
  };
  if (error !== undefined) {
    throw new NcError(error.code, error.message, error.ids ?? []);
  }
};

/** Checks the name, as `nc.open` does. */
const checkName = (name: unknown) => {
  if (typeof name !== "string" || !NAME.test(name)) {
    throw new NcError("invalidValue", texts.NOT_ADATABASE_NAME);
  }
};

/** Deletes the database in a worker of its own, through `platform`. */
export const deleteWith = async (
  options: DeleteOptions,
  platform: Platform,
): Promise<void> => {
  checkName(options.name);
  const run = async () => {
    const core = platform.startWorker();
    try {
      refusedIn(await core.call(deleteRequest(options)));
    } finally {
      core.terminate();
    }
    await platform.markers?.forget?.(options.name).catch(() => {});
  };
  if (platform.locks === undefined) return run();
  await platform.locks.request(
    `nocentraldb/${options.name}`,
    { ifAvailable: true },
    async (lock) => {
      if (lock === null) {
        throw new NcError("invalidValue", texts.DATABASE_OWNED_BY_ATAB);
      }
      await run();
    },
  );
};

/** Deletes the database through the native core `core`. */
const deleteNative = async (
  core: NativeCore,
  options: DeleteOptions,
): Promise<void> => {
  const deleter = deleterOf(core);
  if (deleter === undefined) {
    throw new NcError("invalidValue", texts.NOT_ANATIVE_CORE);
  }
  checkName(options.name);
  refusedIn(await deleter(deleteRequest(options)));
};

/** Deletes a closed database with its keys (RFC 0009, "Deleting a database"). */
export const deleteDatabase = (options: DeleteOptions): Promise<void> =>
  options.core !== undefined
    ? deleteNative(options.core, options)
    : deleteWith(options, {
        locks:
          typeof navigator !== "undefined" && navigator.locks !== undefined
            ? (navigator.locks as unknown as Platform["locks"])
            : undefined,
        startWorker,
        markers: browserMarkers(),
      });
