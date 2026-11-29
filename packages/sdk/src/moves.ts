// Moving objects to another space over the bridge (NOC-476; RFC 0016, "The
// SDK call and its notice"; RFC 0009, "Moving an object";
// crates/nocentraldb/src/bridge/moves.rs). `space.move` takes the objects
// the SDK read, as `createAdHoc` does, and a space handle. Internal: the
// package's entry does not reach it.

import type { readObjects } from "./adHoc.ts";
import type { Space } from "./db.ts";
import * as texts from "./texts.ts";

type Id = string;
type Ask = (call: string, args: Record<string, unknown>) => Promise<unknown>;

/** The move calls of the space `space`. */
export const movesOf = (
  ask: Ask,
  read: ReturnType<typeof readObjects>,
  space: Id,
) => ({
  move: async (
    objects: readonly object[],
    destination: { readonly id: Id },
  ): ReturnType<Space["move"]> => {
    const named = objects.map((object) =>
      read.sourceOf(object, texts.MOVE_NOT_READ),
    );
    const { notice, ids, clearedLinks } = (await ask("space.move", {
      space,
      objects: named,
      destination: destination.id,
    })) as Awaited<ReturnType<Space["move"]>>;
    // The core also answers `conflicts`, `[{ id, field }]`; the SDK gives
    // it once the owner decides its shape (NOC-476, Q1).
    return { notice, ids, clearedLinks };
  },
});
