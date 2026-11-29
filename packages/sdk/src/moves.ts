// Moving objects to another space, and what moved out of a space, over the
// bridge (NOC-476; RFC 0016, "The SDK call and its notice", "Later edits",
// "Two moves at once"; RFC 0009, "Moving an object";
// crates/nocentraldb/src/bridge/moves.rs). `space.move` takes the objects
// the SDK read, as `createAdHoc` does, and a space handle; `space.moves`
// gives later edits flat on their kind, carries them over by name, and lists
// two moves at once, in the shapes the owner decided (Carsten, 2026-11-29,
// NOC-645). Internal: the package's entry does not reach it.

import type { readObjects } from "./adHoc.ts";
import type { Space } from "./db.ts";
import type { LaterEdit } from "./laterEdit.ts";
import * as texts from "./texts.ts";

type Id = string;
type Ask = (call: string, args: Record<string, unknown>) => Promise<unknown>;
/** `object`, read from `collection`, with each value as a read gives it. */
type Dated = (
  collection: string,
  object: Record<string, unknown>,
) => Record<string, unknown>;

/** A later edit as the core answers it: with its collection, which the SDK reads its values by. */
type CoreEdit = Record<string, unknown> & {
  collection: string;
  field?: string;
  value?: unknown;
  $space?: never;
};

/** The move calls of the space `space`. */
export const movesOf = (
  ask: Ask,
  read: ReturnType<typeof readObjects>,
  space: Id,
  dated: Dated,
): Pick<Space, "move" | "moves"> => {
  /** `edit` as the app reads it: its value as a read gives it, and no collection. */
  const laterEdit = ({ collection, ...edit }: CoreEdit): LaterEdit => {
    if (
      edit.kind === "set" &&
      edit.field !== undefined &&
      edit.value !== null
    ) {
      const object = dated(collection, {
        $space: space,
        [edit.field]: edit.value,
      });
      edit.value = object[edit.field];
    }
    return edit as unknown as LaterEdit;
  };
  return {
    move: async (
      objects: readonly object[],
      destination: { readonly id: Id },
    ): ReturnType<Space["move"]> => {
      const named = objects.map((object) =>
        read.sourceOf(object, texts.MOVE_NOT_READ),
      );
      return (await ask("space.move", {
        space,
        objects: named,
        destination: destination.id,
      })) as Awaited<ReturnType<Space["move"]>>;
    },
    moves: {
      laterEdits: async () => {
        const later = (await ask("space.moves.laterEdits", { space })) as {
          id: Id;
          space: Id;
          edits: CoreEdit[];
        }[];
        return later.map((object) => ({
          id: object.id,
          space: object.space,
          edits: object.edits.map(laterEdit),
        }));
      },
      carryOver: async (edits: readonly LaterEdit[]) =>
        (await ask("space.moves.carryOver", {
          space,
          edits: edits.map(({ id, change, position }) => ({
            id,
            change,
            position,
          })),
        })) as Awaited<ReturnType<Space["moves"]["carryOver"]>>,
      conflicts: async () =>
        (await ask("space.moves.conflicts", { space })) as Awaited<
          ReturnType<Space["moves"]["conflicts"]>
        >,
    },
  };
};
