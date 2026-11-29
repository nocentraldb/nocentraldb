// space.references over the bridge (RFC 0018, "An end that moves";
// crates/nocentraldb/src/bridge/references.rs). The names are the owner's
// (Carsten, 2026-11-29, NOC-622 Q3). Internal: the package's entry reaches
// only the types, through `Space`.

type Id = string;
type Ask = (call: string, args: Record<string, unknown>) => Promise<unknown>;

/** A reference this member reads through the trace of a move: the field `field` of the object `id` of the collection named `collection`, and `now`, the target in the space its traces lead to (RFC 0018, "An end that moves"). */
export interface StaleReference {
  readonly collection: string;
  readonly id: Id;
  readonly field: string;
  readonly now: { readonly space: Id; readonly id: Id };
}

/** The references of one space that this member reads through a trace. */
export interface References {
  /** Each reference of a live object of this space whose target this member's copies hold as the trace of a move, with the space the traces lead to, up to 8 in a row; by collection, object and field. Computed from the member's copies when the app asks. */
  throughTraces(): Promise<StaleReference[]>;
  /** Writes each reference of `stale` with the space it names now, as one write of this space. An end of an edge is followed by replacing the edge: the write deletes it and creates the edge of its new ends with its fields copied, and `ids` gives each new edge's id, in the order of `stale` (Carsten, 2026-11-29, NOC-622 Q2 A). A reference `throughTraces` does not list as it is now is refused with `invalidValue`, and nothing is written. */
  follow(
    stale: readonly StaleReference[],
  ): Promise<{ readonly change: string; readonly ids: readonly Id[] }>;
}

/** The references of the space `space`. */
export const referencesOf = (ask: Ask, space: Id): References => ({
  throughTraces: async () =>
    (await ask("references.throughTraces", { space })) as StaleReference[],
  follow: async (stale) =>
    (await ask("references.follow", {
      space,
      stale: stale.map(({ collection, id, field, now }) => ({
        collection,
        id,
        field,
        now: { space: now.space, id: now.id },
      })),
    })) as { readonly change: string; readonly ids: readonly Id[] },
});
