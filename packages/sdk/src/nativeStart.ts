// What each native core starts (nativeCore.ts): `tauri()` makes one, and
// `nc.open` starts it. Internal.

import type { Core } from "./connect.ts";
import type { NativeCore } from "./nativeCore.ts";

const starts = new WeakMap<NativeCore, () => Core>();

/** A native core that starts with `start`. */
export const nativeCore = (start: () => Core): NativeCore => {
  const core = Object.freeze({}) as NativeCore;
  starts.set(core, start);
  return core;
};

/** What `core` starts, or `undefined` for a value no native core gave. */
export const startOf = (core: NativeCore): (() => Core) | undefined =>
  starts.get(core);
