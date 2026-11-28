// The transaction a space's write records (RFC 0009, "One write, one
// change"): each create, update, delete and restore as an op of the
// bridge's `write`, in the order recorded.

import type { Tx } from "./db.ts";
import { collectionStates } from "./describeModel.ts";
import { NcError } from "./error.ts";
import * as texts from "./texts.ts";

type AnyCollection = Parameters<Tx["delete"]>[0];

/** Whether `collection` is an edge collection (RFC 0018, "`nc.edge`"). */
const isEdge = (collection: AnyCollection): boolean =>
  collectionStates.get(collection)?.edge !== undefined;

/** The op of `space.create` of an edge: without an id, which the core derives from the ends and answers in `ids` (RFC 0018, "Unique per pair"). */
export const edgeCreate = (
  collection: AnyCollection,
  name: string,
  values: unknown,
): Record<string, unknown>[] | undefined =>
  isEdge(collection) ? [{ op: "create", collection: name, values }] : undefined;

/** The ops `record` records, with `nameOf` naming a collection, `values` turning written values into the bridge's and `randomId` drawing a new object's id. `tx.create` of an edge is refused with `notSupported`: it returns an id at once, and an edge's id derives from its ends in the core (NOC-620). */
export const recordOps = (
  record: (tx: Tx) => void,
  nameOf: (collection: AnyCollection) => string,
  values: (collection: string, written: Record<string, unknown>) => unknown,
  randomId: () => string,
): Record<string, unknown>[] => {
  const ops: Record<string, unknown>[] = [];
  const tx: Tx = {
    create: (collection, written) => {
      const name = nameOf(collection);
      if (isEdge(collection)) {
        throw new NcError("notSupported", texts.edgeCreateInWrite(name));
      }
      const created = randomId();
      ops.push({
        op: "create",
        collection: name,
        id: created,
        values: values(name, written),
      });
      return created;
    },
    update: (collection, object, written) => {
      const name = nameOf(collection);
      ops.push({
        op: "update",
        collection: name,
        id: object,
        values: values(name, written),
      });
    },
    delete: (collection, object) => {
      ops.push({ op: "delete", collection: nameOf(collection), id: object });
    },
    restore: (collection, object) => {
      ops.push({ op: "restore", collection: nameOf(collection), id: object });
    },
  };
  record(tx);
  return ops;
};
