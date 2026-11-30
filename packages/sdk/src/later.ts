// One later edit of a moved object, as `space.moves.laterEdits()` gives it
// and `space.moves.carryOver` takes it (NOC-476; RFC 0016, "Later edits";
// the shape the owner decided on NOC-645, Carsten, 2026-11-29).

type Id = string;

/**
 * One later edit (RFC 0016, "Later edits"): an operation of the old space on a moved object that its move did not see. It is named by the object `id`, the `change` that holds it and its `position` there, which is all `space.moves.carryOver` reads of it, and is flat on its `kind`: a `"set"` of a field (`value` `null` for a clear), an `"add"` or `"remove"` of a set's or many links' `elements`, a `"delete"` or `"restore"` of the object, or `"other"`, one the SDK cannot write again, such as a personal value, a plugin's operation, a rich-text update or a create (Carsten, 2026-11-29, NOC-645).
 */
export type LaterEdit =
  | {
      readonly id: Id;
      readonly change: string;
      readonly position: number;
      readonly kind: "set";
      readonly field: string;
      readonly value: unknown;
    }
  | {
      readonly id: Id;
      readonly change: string;
      readonly position: number;
      readonly kind: "add" | "remove";
      readonly field: string;
      readonly elements: readonly unknown[];
    }
  | {
      readonly id: Id;
      readonly change: string;
      readonly position: number;
      readonly kind: "delete" | "restore" | "other";
    };
