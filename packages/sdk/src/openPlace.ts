// What `nc.open`'s options say of where a browser database lives, checked
// before a core starts (RFC 0009, "Open and close"): its name, and a
// database in memory, which takes none (NOC-810). Internal.

import { NcError } from "./error.ts";
import * as texts from "./texts.ts";

/** The rule RFC 0006 sets for a browser database's name ("The browser"). */
const NAME = /^[a-z0-9_-]{1,64}$/;

/** Refuses a name that breaks that rule with `invalidValue`. */
export const checkName = (name: string | undefined) => {
  if (name !== undefined && !NAME.test(name)) {
    throw new NcError("invalidValue", texts.NOT_ADATABASE_NAME);
  }
};

/** Refuses `inMemory` with a `name`, which name two places, with `invalidValue`. */
export const checkInMemory = (options: {
  inMemory?: boolean;
  name?: string;
}) => {
  if (options.inMemory === true && options.name !== undefined) {
    throw new NcError("invalidValue", texts.IN_MEMORY_WITH_NAME);
  }
};
