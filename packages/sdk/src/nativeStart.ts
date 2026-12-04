// What each native core starts (native.ts): `tauri()` makes one, and
// `nc.open` starts it; `nc.deleteDatabase` sends its request to it
// (NOC-531). Internal.

import type { Core } from "./connect.ts";
import type { NativeCore } from "./native.ts";

/** What a native core does: start a session, and answer one bridge request that deletes a database. */
interface Native {
  start: () => Core;
  deleteDatabase?: (request: Uint8Array) => Promise<Uint8Array>;
}

const natives = new WeakMap<NativeCore, Native>();

/** A native core that starts with `start`, and deletes a database with `deleteDatabase` where it can. */
export const nativeCore = (
  start: () => Core,
  deleteDatabase?: Native["deleteDatabase"],
): NativeCore => {
  const core = Object.freeze({}) as NativeCore;
  natives.set(core, { start, deleteDatabase });
  return core;
};

/** What `core` starts, or `undefined` for a value no native core gave. */
export const startOf = (core: NativeCore): (() => Core) | undefined =>
  natives.get(core)?.start;

/** How `core` deletes a database, or `undefined` for a value no native core gave. */
export const deleterOf = (
  core: NativeCore,
): Native["deleteDatabase"] | undefined => natives.get(core)?.deleteDatabase;
