// The schema functions of RFC 0005 (docs/rfc/0005-schema-and-model-lock.md),
// as far as `ncdb model build` needs them: a developer declares the model
// with them, and `ncdb model build` reads the description that `model`
// keeps under a hidden key and turns it into model.lock.json. The rules of
// the model (names, personal fields, indexes, the additive-change rule) are
// checked by the core when it builds the lock, not here, so that the build
// and the device check apply the same rules.
//
// Only `nc` and its members are public names; the interfaces below are not
// exported, so an app cannot name them. Each type carries a brand (a key it
// is never given at run time), so a collection, a name and an index cannot be
// passed for one another. A field's brands also carry what it reads as and
// whether it is deprecated, and a collection's carry its fields, which is
// what `Infer` reads.

import { edit } from "./anchored.ts";
import type { Query } from "./db.ts";
import {
  type CollectionState,
  collectionStates,
  describeModel,
  type FieldState,
  fieldStates,
  type IndexState,
  indexStates,
  type NamedRefusal,
  names,
} from "./describeModel.ts";
import type { NcStoredFile } from "./files.ts";
import { fromMarkdown } from "./markdown.ts";
import { makeQuery } from "./query.ts";

/** What every field of the model carries: what it reads as (`T`), and whether it is deprecated (`D`). */
interface Value<T = unknown, D extends boolean = false> {
  readonly "nc.reads": T;
  readonly "nc.deprecated": D;
}

/** A field of the model that reads as `T`, deprecated when `D` is true: its type, and the modifiers chained after it. */
interface Field<T = unknown, D extends boolean = false> extends Value<T, D> {
  /** Marks the field as personal, about `person`: `"self"` or a link field of the same collection. */
  personal(options: { person: string }): Field<T, D>;
  /** Adds a description, which is copied into the lock. */
  describe(text: string): Field<T, D>;
  /** Hides the field from the app, and keeps it in the model and the data. */
  deprecated(reason: string): Field<T, true>;
}

/** A reference field, deprecated when `D` is true: it takes `describe` and `deprecated`, and cannot be personal (RFC 0005, "References into another space"). */
interface Ref<D extends boolean = false, T extends string = string>
  extends Value<Target, D> {
  /** The collections the reference may name, which an index through it reads (RFC 0018, "An index through a reference"). */
  readonly "nc.targets": T;
  /** Adds a description, which is copied into the lock. */
  describe(text: string): Ref<D, T>;
  /** Hides the field from the app, and keeps it in the model and the data. */
  deprecated(reason: string): Ref<true, T>;
}

/** The names of the collections `nc.ref` takes: one, or a list. */
type TargetNames<T extends string | readonly string[]> =
  T extends readonly (infer N extends string)[] ? N : T & string;

/** A rich-text field, deprecated when `D` is true: it reads as its Markdown, takes `describe` and `deprecated`, and cannot be personal (RFC 0013, "The field in the schema and the lock"). */
interface RichText<D extends boolean = false> extends Value<string, D> {
  readonly "nc.richText": true;
  /** Adds a description, which is copied into the lock. */
  describe(text: string): RichText<D>;
  /** Hides the field from the app, and keeps it in the model and the data. */
  deprecated(reason: string): RichText<true>;
}

/** The fields of a collection, by name. */
type Fields = Record<string, Value<unknown, boolean>>;

/** A collection of the model with the fields `F` and the indexes `I`, deprecated when `D` is true and an edge collection when `E` is: its fields, and the places for computed fields, views and indexes. `tx.create` on an edge returns `void`, since the core derives its id (Carsten, 2026-11-28, NOC-620). */
interface Collection<
  F extends Fields = Fields,
  D extends boolean = false,
  I extends Indexes = Indexes,
  E extends boolean = boolean,
  M = unknown,
> {
  readonly "nc.collection": F;
  readonly "nc.deprecated": D;
  readonly "nc.edge": E;
  /** A query of every declared index, by name (RFC 0009, "Queries and indexes"). */
  readonly indexes: {
    readonly [K in keyof I]: Query<ItemOf<F, I[K], M>, EqualOf<F, I[K], M>>;
  };
  /** Hides the collection from the app, and keeps it in the model and the data. */
  deprecated(reason: string): Collection<F, true, I, E, M>;
}

/** The declared indexes of a collection, by name. */
type Indexes = Record<string, Index>;

/** The fields of `F` that are not deprecated, each optional, as the app reads them. */
type Readable<F extends Fields> = {
  [K in keyof F as F[K] extends Value<unknown, true>
    ? never
    : K]?: F[K]["nc.reads"];
};

/** An object of a collection with the fields `F`, as a read gives it: its fields and its ids (RFC 0009, "Get by id"). */
type Item<F extends Fields> = Readable<F> & {
  readonly $id: ObjectId;
  readonly $space: SpaceId;
  readonly $deleted: boolean;
};

/** The values `.where` and `.equal` take for the first `N` fields `K` of a collection with the fields `F`: one per field, of that field's type, or `null` for an unset field (RFC 0006, "Declared indexes and ordered pages"). */
type EqualValues<
  F extends Fields,
  K extends readonly string[],
  N extends number,
  M,
  Taken extends readonly unknown[] = [],
> = Taken["length"] extends N
  ? Taken
  : K extends readonly [
        infer H extends string,
        ...infer R extends readonly string[],
      ]
    ? EqualValues<
        F,
        R,
        N,
        M,
        [...Taken, Exclude<KeyReads<F, H, M>, undefined> | null]
      >
    : Taken;

/** What the index key `H` of a collection with the fields `F` reads as: its own field's type, or for a through key `reference.field` the type of that field in the collections the reference names, in the model `M` (RFC 0018, "An index through a reference"). */
type KeyReads<
  F extends Fields,
  H extends string,
  M,
> = H extends `${infer R}.${infer G}`
  ? unknown extends M
    ? unknown
    : TargetFields<M, RefTargets<F, R>>[G &
        keyof TargetFields<M, RefTargets<F, R>>]["nc.reads"]
  : F[H & keyof F]["nc.reads"];

/** The collections the reference field `R` of `F` may name. */
type RefTargets<F extends Fields, R extends string> =
  F[R & keyof F] extends Ref<boolean, infer T> ? T : never;

/** The fields of the collections `T` of the model `M`. */
type TargetFields<M, T> = FieldsOf<M[T & keyof M]>;

/** The fields of a collection. */
type FieldsOf<C> =
  C extends Collection<infer F, boolean, Indexes, boolean, unknown>
    ? F
    : Fields;

/** The references the keys `K` of an index read through. */
type ThroughRefs<K extends readonly string[]> = K[number] extends infer H
  ? H extends `${infer R}.${string}`
    ? R
    : never
  : never;

/** An object of a page of the index `X` of a collection with the fields `F`, in the model `M`: for an index through a reference, with each target under `$targets`, as a read of it gives it (RFC 0018, "The form"). */
type ItemOf<F extends Fields, X, M> =
  X extends Index<infer K>
    ? [ThroughRefs<K>] extends [never]
      ? Item<F>
      : Item<F> & {
          readonly $targets: {
            readonly [R in ThroughRefs<K>]: Item<
              TargetFields<M, RefTargets<F, R>>
            >;
          };
        }
    : Item<F>;

/** The values `.equal` takes for the index `X` of a collection with the fields `F`, in the model `M`. */
type EqualOf<F extends Fields, X, M = unknown> =
  X extends Index<infer K, infer N> ? EqualValues<F, K, N, M> : readonly [];

/** The collections `C` of a model, each knowing the model `M`, so that an index through a reference reads its target's fields. */
type InModel<C, M> = {
  [K in keyof C]: C[K] extends Collection<
    infer F,
    infer D,
    infer I,
    infer E,
    unknown
  >
    ? Collection<F, D, I, E, M>
    : C[K];
};

/** The collections of a model without the deprecated ones, which the app does not see. */
type Visible<C> = {
  [K in keyof C as C[K] extends Collection<Fields, true> ? never : K]: C[K];
};

/** A choice option the lock does not list yet, kept as written (RFC 0009, "Get by id"). */
export type Unknown = { unknown: string };

/**
 * An object of the collection `C` as the app reads it (RFC 0005, "Types for
 * the app"): every field optional, without the deprecated ones. A choice
 * reads as its options or `Unknown`, an `nc.int` as a `number`, an
 * `nc.date` as a `"YYYY-MM-DD"` string, an `nc.timestamp` as a `Date`, a set as
 * an array, a link as an object id, a reference as `{ space, id }`, an inline
 * file as `{ bytes, name, type, size }`
 * (RFC 0009, "Get by id").
 */
export type Infer<C extends Collection<Fields, boolean>> =
  C extends Collection<infer F, false>
    ? {
        [K in keyof F as F[K] extends Value<unknown, true>
          ? never
          : K]?: F[K]["nc.reads"];
      }
    : never;

/** A computed field or a view: named now, designed by a later RFC. */
interface Named {
  readonly "nc.named": true;
}

/** A declared index on the fields `K`, whose first `N` a query fixes with equality. */
interface Index<
  K extends readonly string[] = readonly string[],
  N extends number = number,
> {
  readonly "nc.index": true;
  readonly "nc.fields": K;
  readonly "nc.equal": N;
}

/** The field names of an index's entries, in order. */
type Names<E extends readonly (string | { field: string })[]> = {
  [P in keyof E]: E[P] extends string
    ? E[P]
    : E[P] extends { field: infer N extends string }
      ? N
      : never;
};

/** The key under which `model` keeps the function that describes the model for `ncdb model build`. */
const DESCRIBE = Symbol.for("nocentraldb.model.describe");

/** An object id, as a link reads: its 16 bytes as 32 lowercase hex digits (RFC 0009, "Get by id"). */
type ObjectId = string;

/** A space id, in the form `$space` carries it. */
type SpaceId = string;

/** A reference as the app reads it: the target's space id and object id, without its state (RFC 0009, "Get by id"). */
type Target = { space: SpaceId; id: ObjectId };

/** An inline file as the app reads it: its bytes, its name if it has one, its media type and its length in bytes (RFC 0009, "Get by id"; Carsten, 2026-12-05, NOC-804). A write takes `{ bytes, name, type }`, `name` and `type` optional. */
type InlineFile = {
  bytes: Uint8Array;
  name?: string;
  type: string;
  size: number;
};

/** The field with this state; each modifier returns a new field. */
const field = <T>(state: FieldState): Field<T> => {
  const made = {
    personal: ({ person }: { person: string }) => field({ ...state, person }),
    describe: (text: string) => field({ ...state, description: text }),
    deprecated: (reason: string) => field({ ...state, deprecated: reason }),
  } as unknown as Field<T>;
  fieldStates.set(made, state);
  return made;
};

/** A field without `personal`, with this state: a reference (RFC 0005, "References into another space") or rich text (RFC 0013). */
const unpersonal = <F>(state: FieldState): F => {
  const made = {
    describe: (text: string) => unpersonal({ ...state, description: text }),
    deprecated: (reason: string) =>
      unpersonal({ ...state, deprecated: reason }),
  } as unknown as F;
  fieldStates.set(made as object, state);
  return made;
};

const basic = <T>(type: string, options?: readonly string[]): Field<T> =>
  field({
    spec:
      options === undefined
        ? { kind: "basic", type }
        : { kind: "basic", type, options: [...options] },
  });

const targets = (target: string | readonly string[]): string[] =>
  typeof target === "string" ? [target] : [...target];

/** Declares the model: the collections, by name. */
export function model<C extends Record<string, Collection<Fields, boolean>>>(
  collections: C,
): InModel<Visible<C>, C> {
  const declared = { ...collections };
  Object.defineProperty(declared, DESCRIBE, {
    value: () => describeModel(declared),
    enumerable: false,
  });
  return declared as unknown as InModel<Visible<C>, C>;
}

/** Declares a collection: its fields by name, and its computed fields, views and indexes. */
export function collection<
  F extends Fields,
  const I extends Indexes = Record<never, never>,
>(
  fields: F,
  options: {
    computed?: Record<string, Named>;
    views?: Record<string, Named>;
    indexes?: I;
  } = {},
): Collection<F, false, I, false> {
  return makeCollection({
    fields: { ...fields },
    computed: { ...options.computed },
    views: { ...options.views },
    indexes: { ...options.indexes },
  });
}

/** The ends of an edge: two names, each with a collection or a list of collections, as `nc.ref` takes them. */
type Ends = Record<string, string | readonly string[]>;

/** The end fields of an edge with the ends `E`: each an `nc.ref` field of its name. */
type EndFields<E extends Ends> = {
  [K in keyof E]: Ref<false, TargetNames<E[K]>>;
};

/** The end indexes of an edge with the ends `E`: `by` and each end's name with a capital first letter, each `nc.index({ where: [end] })`. */
type EndIndexes<E extends Ends> = {
  [K in keyof E & string as `by${Capitalize<K>}`]: Index<[K], 1>;
};

/** The name of the index of the end `end`: `by` and the end's name with a capital first letter. */
const endIndex = (end: string): string =>
  `by${end.charAt(0).toUpperCase()}${end.slice(1)}`;

/**
 * Declares an edge collection (RFC 0018, "The form"): exactly two ends,
 * each an `nc.ref` field of its name, which may live in the edge's own space
 * or in another; `fields` and `options` as `nc.collection` takes them. The
 * build adds one index per end, `by` and the end's name with a capital first
 * letter, such as `byProject`, each `nc.index({ where: [end] })`. An edge's id
 * derives from its ends, so one pair holds one edge in a space, and its ends
 * never change: an update of an end is refused with `notAllowed`. The core
 * derives the id, so `tx.create` on an edge returns `void`, and the id comes
 * back in the write's `ids`.
 */
export function edge<
  const E extends Ends,
  F extends Fields = Record<never, never>,
  const I extends Indexes = Record<never, never>,
>(
  ends: E,
  fields?: F,
  options: {
    computed?: Record<string, Named>;
    views?: Record<string, Named>;
    indexes?: I;
  } = {},
): Collection<EndFields<E> & F, false, EndIndexes<E> & I, true> {
  const names = Object.keys(ends);
  const declared = { ...fields };
  const own = { ...options.indexes };
  const endFields = Object.fromEntries(
    names.map((end) => [end, ref(ends[end] as string | readonly string[])]),
  );
  const endIndexes = Object.fromEntries(
    names.map((end) => [endIndex(end), index({ where: [end] })]),
  );
  const field = names.find((end) => Object.hasOwn(declared, end));
  const taken = names.find((end) => Object.hasOwn(own, endIndex(end)));
  const refusal =
    names.length !== 2
      ? ({ kind: "ends", count: names.length } as const)
      : field !== undefined
        ? ({ kind: "field", field } as const)
        : taken !== undefined
          ? ({ kind: "index", index: endIndex(taken), end: taken } as const)
          : undefined;
  return makeCollection<EndFields<E> & F, false, EndIndexes<E> & I, true>({
    fields: { ...endFields, ...declared },
    computed: { ...options.computed },
    views: { ...options.views },
    indexes: { ...endIndexes, ...own },
    edge: { ends: names, refusal },
  });
}

/** The collection with this state; `deprecated` returns a new collection. */
const makeCollection = <
  F extends Fields,
  D extends boolean,
  I extends Indexes,
  E extends boolean = false,
>(
  state: CollectionState,
): Collection<F, D, I, E> => {
  const made: Record<string, unknown> = {
    deprecated: (reason: string) =>
      makeCollection({ ...state, deprecated: reason }),
  };
  made.indexes = Object.fromEntries(
    Object.keys(state.indexes).map((name) => [name, makeQuery(made, name)]),
  );
  collectionStates.set(made, state);
  return made as unknown as Collection<F, D, I, E>;
};

/** A string, basic value. */
export const string = (): Field<string> => basic("ncdb/string");
/** A signed 64-bit integer, basic value. The app reads and writes it as a `number`, a safe integer (RFC 0005, "Types for the app"). */
export const int = (): Field<number> => basic("ncdb/int");
/** A binary64 number, basic value. */
export const float = (): Field<number> => basic("ncdb/float");
/** A boolean, basic value. */
export const boolean = (): Field<boolean> => basic("ncdb/boolean");
/** A choice from a fixed list of options, basic value. */
export const oneOf = <const O extends readonly string[]>(
  options: O,
): Field<O[number] | Unknown> => basic("ncdb/choice", options);
/** A calendar day, basic value, read and written as a `"YYYY-MM-DD"` string, never converted to a time zone (RFC 0005, "Days and points in time"). */
export const date = (): Field<string> => basic("ncdb/date");
/** A point in time to the millisecond, in UTC, basic value, read and written as a `Date` (RFC 0005, "Days and points in time"). */
export const timestamp = (): Field<Date> => basic("ncdb/timestamp");
/** A set of basic values, other than days and points in time. */
export const set = <T>(element: Field<T>): Field<T[]> =>
  field({ spec: { kind: "set", of: element } });
/** A link to one object, in one collection or in one of several. */
export const link = (target: string | readonly string[]): Field<ObjectId> =>
  field({
    spec: { kind: "link", type: "ncdb/link", targets: targets(target) },
  });
/** Links to many objects, in one collection or in several. */
export const links = (target: string | readonly string[]): Field<ObjectId[]> =>
  field({
    spec: { kind: "link", type: "ncdb/links", targets: targets(target) },
  });
/** A reference to one object, which may live in another space, in one collection or in one of several (RFC 0005, "References into another space"). */
export const ref = <const T extends string | readonly string[]>(
  target: T,
): Ref<false, TargetNames<T>> =>
  unpersonal({
    spec: { kind: "link", type: "ncdb/ref", targets: targets(target) },
  });
/** Rich text: a shared document, which reads as its Markdown. `vocabulary` names the nodes and marks its editor uses; a later model may add names, never remove one (RFC 0013, "The field in the schema and the lock"). */
export const richText = Object.assign(
  (options?: {
    vocabulary?: { nodes?: readonly string[]; marks?: readonly string[] };
  }): RichText => {
    const vocabulary = options?.vocabulary;
    return unpersonal({
      spec:
        vocabulary === undefined
          ? { kind: "richText" }
          : {
              kind: "richText",
              vocabulary: {
                nodes: [...(vocabulary.nodes ?? [])],
                marks: [...(vocabulary.marks ?? [])],
              },
            },
    });
  },
  {
    /**
     * A first document from `markdown`, which a create or an update writes into a rich-text field: CommonMark with GitHub's tables, strikethrough and task lists, read by the core into TipTap's standard vocabulary, as the Rust SDK's `RichText::from_markdown` is (RFC 0013, "The first content"). It writes the whole document, and only into a field that holds no content in the copy, on `create` or on a field nothing was written to or whose every block was deleted; on a field with content the write is refused with `richTextNotEmpty`, as replacing a document others may be editing would overwrite their edits. An empty block tag, `<name></name>` on its own, is written as that node when the field's vocabulary declares the name. Markdown the core does not write a document from, such as other HTML or an image, is refused with `invalidValue`. On a core without rich text, the write is refused with `notSupported`, as `space.richText` is. An app that imports a document writes it once this way and edits it from then on.
     */
    fromMarkdown,
    /**
     * An agent's anchored edits at `version`, which `space.readRichText` gave, and which a create or an update writes into the rich-text field the version was read from (RFC 0013, "An agent: anchored edits"). Each edit quotes the Markdown read, which must occur in it exactly once: `{ quote, replacement }` replaces it, `{ after, insert }` adds the blocks of `insert` after the top-level block that holds the end of the quote, such as after a whole list when the quote ends in one of its items, and `{ append }` adds blocks at the end. The edits apply in order, each seeing the ones before, as one change, the smallest one, which merges with everything written since the read. A quote that does not occur is refused with `anchorNotFound`, one that occurs more than once with `anchorAmbiguous`, one with an end inside markup, such as between `**` and its text, with `anchorInsideMarkup`; a version the database no longer holds, 10 minutes after its last use, with `versionExpired`; an edit the core does not make from Markdown yet, such as text inside an HTML tag, HTML in a replacement other than an empty block tag `<name></name>` of a node the field's vocabulary declares, which a replacement may add, move or drop, or a mention in the middle of a run of text, with `editNotSupported`; and a version read from another field with `invalidValue`. A refusal writes nothing, and its message never holds the quote.
     */
    edit,
  },
);
/** A file. With `inline: true`, an inline file: at most 256 KiB, in the log, so every member of the space holds it, read as `{ bytes, name, type, size }` and written as `{ bytes, name, type }`, `type` "application/octet-stream" when left out; a larger one is refused with `fileTooLarge` (RFC 0022, "The inline file"). Without it, a stored file of up to 1 GiB, beside the log: read as an `NcStoredFile`, `{ id, name, type, size }`, and written as one `space.files.add` returned or a read gave; its bytes come through `space.files` (RFC 0009, "Files"). */
export const file: {
  (options: { inline: true }): Field<InlineFile>;
  (options?: { inline?: false }): Field<NcStoredFile>;
} = ((options?: { inline?: boolean }) =>
  options?.inline === true
    ? field({ spec: { kind: "basic", type: "ncdb/file", inline: true } })
    : field({ spec: { kind: "storedFile" } })) as never;
/** A stream: reserved, its field type belongs to a later RFC. */
export const stream = (): Field<never> =>
  field({ spec: { kind: "reserved", name: "nc.stream" } });

const name = (): Named => {
  const made = {} as Named;
  names.add(made);
  return made;
};

/** A computed function: named now, its arguments belong to the computed-fields RFC. */
export const reach = (..._args: unknown[]): Named => name();
/** A view: named now, its arguments belong to the computed-fields RFC. */
export const view = (..._args: unknown[]): Named => name();

/** An index in the named form (RFC 0018, "Named equality and order in an index"): the fields a query fixes with equality, `where`, and the fields that order the result, `orderBy`, each ascending unless its name starts with `-`. */
type NamedIndex<
  W extends readonly string[] = readonly string[],
  O extends readonly string[] = readonly string[],
> = { where?: W; orderBy?: O; scope?: "space" };

/** The field names of `orderBy`, without the `-` of a descending one. */
type Unsigned<O extends readonly string[]> = {
  [P in keyof O]: O[P] extends `-${infer N}` ? N : O[P];
};

/**
 * Declares an index in the named form: `where` lists the fields a query
 * fixes with `.where(...)`, in index order, and `orderBy` the fields that
 * order the result, each ascending unless its name starts with `-`; with
 * `scope: "space"` it runs in one space at a time instead of across every
 * space of the member. It builds the same lock entry as today's form with
 * the `where` fields first and `equal` their count (RFC 0018, "Named equality and order in an index").
 */
export function index<
  const W extends readonly string[] = readonly [],
  const O extends readonly string[] = readonly [],
>(spec: NamedIndex<W, O>): Index<[...W, ...Unsigned<O>], W["length"]>;
/** Declares an index: fields in index order, each ascending unless it says otherwise, how many leading fields a query fixes with equality (`equal`, 0 by default), and with `scope: "space"` an index that runs in one space at a time instead of across every space of the member. */
export function index<
  const K extends readonly (
    | string
    | { field: string; direction: "asc" | "desc" }
  )[],
  const N extends number = 0,
>(fields: K, options?: { equal?: N; scope?: "space" }): Index<Names<K>, N>;
export function index(
  given: readonly (string | IndexField)[] | NamedIndex,
  options: { equal?: number; scope?: "space" } = {},
): Index {
  const made = {} as Index;
  indexStates.set(
    made,
    isNamed(given) ? namedState(given) : todayState(given, options),
  );
  return made;
}

type IndexField = { field: string; direction: "asc" | "desc" };

const isNamed = (
  given: readonly (string | IndexField)[] | NamedIndex,
): given is NamedIndex => !Array.isArray(given);

const scoped = (scope: "space" | undefined) =>
  scope === undefined ? {} : { scope };

const todayState = (
  fields: readonly (string | IndexField)[],
  options: { equal?: number; scope?: "space" },
): IndexState => ({
  fields: fields.map((entry) =>
    typeof entry === "string"
      ? { field: entry, direction: "asc" }
      : { field: entry.field, direction: entry.direction },
  ),
  equal: options.equal ?? 0,
  ...scoped(options.scope),
});

const namedState = (spec: NamedIndex): IndexState => {
  const where = spec.where ?? [];
  const orderBy = (spec.orderBy ?? []).map(
    (name): IndexField =>
      name.startsWith("-")
        ? { field: name.slice(1), direction: "desc" }
        : { field: name, direction: "asc" },
  );
  return {
    fields: [
      ...where.map((field): IndexField => ({ field, direction: "asc" })),
      ...orderBy,
    ],
    equal: where.length,
    ...scoped(spec.scope),
    named: refusal(where, orderBy),
  };
};

/** What the build refuses in a named index, when anything. */
const refusal = (
  where: readonly string[],
  orderBy: readonly IndexField[],
): NamedRefusal | undefined => {
  if (where.length + orderBy.length === 0) return { kind: "noField" };
  const ordered = orderBy.map((entry) => entry.field);
  for (const list of [where, ordered]) {
    const twice = list.find((name, i) => list.indexOf(name) !== i);
    if (twice !== undefined) return { kind: "twice", field: twice };
  }
  const both = where.find((name) => ordered.includes(name));
  return both === undefined ? undefined : { kind: "both", field: both };
};

export { pairingAnswer } from "./account.ts";
/** Opens this member's database (RFC 0009, "Open and close"). */
/** Field operations on sets and many links (RFC 0009, "Field operations per field type"). */
export { add, open, remove } from "./db.ts";
export { deleteDatabase } from "./deletion.ts";
export { erasureRequest, signOffs } from "./erase.ts";
/** The one error class the SDK throws (RFC 0009, "Errors"). */
export { NcError as Error } from "./error.ts";
export { invitation } from "./members.ts";
/** Whether bytes carry an account signature of an account, without a database (RFC 0009, "Accounts and devices"; NOC-862). */
export { verifyAccountSignature } from "./signature.ts";
/** The 256 words that may stand at a position of a fingerprint, for an app that completes what the person types (RFC 0019, "In the SDK"). */
export { fingerprintWordList } from "./words.ts";
