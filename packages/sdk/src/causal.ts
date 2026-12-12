// The causal version of objects over the bridge (NOC-827; RFC 0009, "The
// causal version of objects"; crates/nocentraldb/src/bridge/causal.rs).
// `space.version` answers the core's text as it is, and `space.compare`
// passes two texts as they are: the core reads them, and refuses a text
// that is no version, or a version of another space, with `invalidValue`.

import type { Space } from "./db.ts";

type Id = string;
type Ask = (call: string, args: Record<string, unknown>) => Promise<unknown>;

/**
 * The causal version of objects of one space: the text `space.version` gives, `v1.` and unpadded base64url of the space id and the ids of the latest changes that write the objects. The same read changes give the same text on every member, in both SDKs; a change a copy holds but cannot read yet counts like one it has not received, so an app compares versions with `space.compare`, not by their text. The app stores it as text in the object it derives, and reads nothing else from it.
 */
export type Version = string;

/** The version calls of the space `space`. */
export const causalOf = (
  ask: Ask,
  space: Id,
): Pick<Space, "version" | "compare"> => ({
  version: async (ids: readonly Id[]) =>
    (await ask("space.version", { space, ids: [...ids] })) as Version,
  compare: async (a: Version, b: Version) =>
    (await ask("space.compare", { space, a, b })) as Awaited<
      ReturnType<Space["compare"]>
    >,
});
