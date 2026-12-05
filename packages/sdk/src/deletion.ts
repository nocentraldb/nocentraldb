// `nc.deleteDatabase` (RFC 0009, "Deleting a database"; NOC-531): deletes
// a closed database with its keys, in a browser or through a native core.
// deleteWorker.ts says how. Its file name is one lowercase word: the site's API reference (site/src/api-reference.mjs) links each module of the API report by an anchor in lowercase, which a camelCase name would miss.

import { deleteNative, deleteWith, type Platform } from "./deleteWorker.ts";
import { browserMarkers } from "./markers.ts";
import type { NativeCore } from "./native.ts";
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
