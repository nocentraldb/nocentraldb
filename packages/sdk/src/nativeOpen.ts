// `nc.open` with a native core (RFC 0020, "In the page"): the same checks
// as in a browser before the core starts, then the bridge's calls go to
// the native core instead of a worker. Internal.

import { connect } from "./connect.ts";
import type { Db, open } from "./db.ts";
import { NcError } from "./error.ts";
import { lockOutOfDate } from "./lockCheck.ts";
import type { NativeCore } from "./nativeCore.ts";
import { startOf } from "./nativeStart.ts";
import * as texts from "./texts.ts";

type OpenOptions = Parameters<typeof open>[0];

/** Opens the database through the native core `core`. */
export const connectNative = async (
  core: NativeCore,
  options: OpenOptions,
): Promise<Db> => {
  const start = startOf(core);
  if (start === undefined) {
    throw new NcError("invalidValue", texts.NOT_ANATIVE_CORE);
  }
  // Before the core starts, as in a browser (NOC-323).
  const outOfDate = lockOutOfDate(options.model, options.lock);
  if (outOfDate !== undefined) throw new NcError("lockOutOfDate", outOfDate);
  // Native storage is never evicted, so the page asks the WebView for
  // nothing (RFC 0020, "In the page").
  return connect(start(), { ...options, persistentStorage: "on-request" });
};
