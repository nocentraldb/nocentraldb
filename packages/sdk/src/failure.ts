// The error map the core answers for a call that failed, in a call's
// answer and in a `later` event alike (crates/nocentraldb/src/bridge/
// failed.rs), and the `NcError` the SDK throws for it with every field the
// core set (RFC 0009, "Errors"; NOC-274, NOC-1039, NOC-1035).

import { NcError } from "./error.ts";

/** An error as the core answers it. */
export type Failure = {
  code: string;
  message: string;
  ids?: string[];
  fingerprint?: string;
  position?: 1 | 2;
  triesLeft?: number;
  reason?: "lapsed" | "withdrawn" | "answered" | "notWaiting" | "replaced";
};

/** The `NcError` for the core's `failure`. */
export const ncError = (failure: Failure): NcError => {
  const { code, message, ids, fingerprint, position, triesLeft, reason } =
    failure;
  return new NcError(code, message, ids ?? [], fingerprint, {
    position,
    triesLeft,
    reason,
  });
};
