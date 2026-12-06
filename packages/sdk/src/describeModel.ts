// What `ncdb model build` reads of the schema functions in nc.ts: the
// state each field, collection and index keeps, and the description of a
// model that `model` hides under a symbol, the core's `Draft` (RFC 0005,
// "The structure of model.lock.json"). Internal: nc.ts re-exports none of it.

import * as texts from "./texts.ts";

/** A field's type, as the lock names it. */
export type Spec =
  | { kind: "basic"; type: string; options?: string[]; inline?: true }
  | { kind: "storedFile" }
  | { kind: "set"; of: object }
  | {
      kind: "link";
      type: "ncdb/link" | "ncdb/links" | "ncdb/ref";
      targets: string[];
    }
  | { kind: "richText"; vocabulary?: Vocabulary }
  | { kind: "reserved"; name: string };

/** A rich-text field's vocabulary: the names of the nodes and the marks its editor uses (RFC 0013, "The field in the schema and the lock"). */
export type Vocabulary = { nodes: string[]; marks: string[] };

/** A field's type with its modifiers. */
export type FieldState = {
  spec: Spec;
  person?: string;
  description?: string;
  deprecated?: string;
};

export type CollectionState = {
  deprecated?: string;
  fields: Record<string, object>;
  computed: Record<string, object>;
  views: Record<string, object>;
  indexes: Record<string, object>;
  /** For an edge collection (RFC 0018, "`nc.edge`"): its end names in order, and what the build refuses in it, if anything. */
  edge?: { ends: string[]; refusal?: EdgeRefusal | undefined };
};

/** An edge the build refuses: one without exactly two ends, one with a field that takes an end's name, or one with an index that takes an end index's name. */
export type EdgeRefusal =
  | { kind: "ends"; count: number }
  | { kind: "field"; field: string }
  | { kind: "index"; index: string; end: string };

export type IndexState = {
  fields: { field: string; direction: "asc" | "desc" }[];
  equal: number;
  scope?: "space";
  /** For the named form: what the build refuses in it, if anything. */
  named?: NamedRefusal | undefined;
};

/** A named index the build refuses: one without a field, one that names a field twice, or one with a field in both `where` and `orderBy`. */
export type NamedRefusal =
  | { kind: "noField" }
  | { kind: "twice"; field: string }
  | { kind: "both"; field: string };

export const fieldStates = new WeakMap<object, FieldState>();
export const collectionStates = new WeakMap<object, CollectionState>();
export const indexStates = new WeakMap<object, IndexState>();
export const names = new WeakSet<object>();

/** The model as `ncdb model build` reads it (the core's `Draft`). */
export const describeModel = (collections: Record<string, object>) => {
  const described: Record<string, unknown> = {};
  for (const [name, declared] of Object.entries(collections)) {
    const state = collectionStates.get(declared);
    if (state === undefined) {
      throw new Error(texts.notACollection(name));
    }
    described[name] = describeCollection(name, state);
  }
  return { collections: described, plugins: {} };
};

const describeCollection = (name: string, state: CollectionState) => {
  const refusal = state.edge?.refusal;
  if (refusal !== undefined) {
    throw new Error(edgeRefused(name, refusal));
  }
  const fields: Record<string, unknown> = {};
  for (const [fieldName, declared] of Object.entries(state.fields)) {
    fields[fieldName] = describeField(`${name}.${fieldName}`, declared);
  }
  const named = (
    place: Record<string, object>,
    notOne: (collection: string, key: string) => string,
  ) =>
    Object.entries(place).map(([key, value]) => {
      if (!names.has(value)) {
        throw new Error(notOne(name, key));
      }
      return key;
    });
  const indexes: Record<string, IndexState> = {};
  for (const [key, value] of Object.entries(state.indexes)) {
    const declared = indexStates.get(value);
    if (declared === undefined) {
      throw new Error(texts.notAnIndex(name, key));
    }
    const { named, ...entry } = declared;
    if (named !== undefined) {
      throw new Error(refused(name, key, named));
    }
    indexes[key] = entry;
  }
  return {
    ...(state.deprecated === undefined ? {} : { deprecated: state.deprecated }),
    ...(state.edge === undefined ? {} : { edge: state.edge.ends }),
    fields,
    computed: named(state.computed, (collection, key) =>
      texts.notAComputedField(collection, key),
    ),
    views: named(state.views, (collection, key) =>
      texts.notAView(collection, key),
    ),
    indexes,
  };
};

const edgeRefused = (collection: string, refusal: EdgeRefusal): string => {
  switch (refusal.kind) {
    case "ends":
      return texts.edgeEndsNotTwo(collection, refusal.count);
    case "field":
      return texts.edgeFieldTakesEndName(collection, refusal.field);
    case "index":
      return texts.edgeIndexTakesEndIndexName(
        collection,
        refusal.index,
        refusal.end,
      );
  }
};

const refused = (
  collection: string,
  key: string,
  named: NamedRefusal,
): string => {
  switch (named.kind) {
    case "noField":
      return texts.indexNamesNoField(collection, key);
    case "twice":
      return texts.indexNamesFieldTwice(collection, key, named.field);
    case "both":
      return texts.indexFieldInWhereAndOrderBy(collection, key, named.field);
  }
};

const describeField = (
  path: string,
  declared: object,
): Record<string, unknown> => {
  const state = fieldStates.get(declared);
  if (state === undefined) {
    throw new Error(texts.notAField(path));
  }
  const { spec } = state;
  const described: Record<string, unknown> = {
    ...describeType(path, spec),
    rule: 1,
  };
  if (state.person !== undefined) described.personal = { person: state.person };
  if (state.description !== undefined)
    described.description = state.description;
  if (state.deprecated !== undefined) described.deprecated = state.deprecated;
  return described;
};

const describeType = (path: string, spec: Spec): Record<string, unknown> => {
  switch (spec.kind) {
    case "basic":
      if (spec.inline) return { type: spec.type, inline: true };
      return spec.options === undefined
        ? { type: spec.type }
        : { type: spec.type, options: spec.options };
    case "storedFile":
      throw new Error(texts.storedFileNotBuilt(path));
    case "link":
      return { type: spec.type, targets: spec.targets };
    case "richText":
      return spec.vocabulary === undefined
        ? { type: "ncdb/richText" }
        : { type: "ncdb/richText", vocabulary: spec.vocabulary };
    case "reserved":
      throw new Error(texts.reservedFieldType(path, spec.name));
    case "set": {
      const element = fieldStates.get(spec.of);
      if (
        element === undefined ||
        element.spec.kind !== "basic" ||
        element.spec.type === "ncdb/date" ||
        element.spec.type === "ncdb/timestamp" ||
        element.spec.type === "ncdb/file"
      ) {
        throw new Error(texts.setElementNotBasic(path));
      }
      if (
        element.person !== undefined ||
        element.description !== undefined ||
        element.deprecated !== undefined
      ) {
        throw new Error(texts.setElementModified(path));
      }
      return { type: "ncdb/set", of: describeType(path, element.spec) };
    }
  }
};
