// nc.deleteDatabase in a browser (NOC-531; RFC 0009, "Deleting a
// database"): it deletes a closed database in a worker of its own, while
// it holds the Web Lock the tab that owns the database holds, so no tab
// takes the database meanwhile; a database a tab owns is refused before
// any worker starts. Once the core deleted it, the SDK forgets its record
// that the browser opened it (storageLost.ts), so the next open is a first
// one, not a lost one.
import { expect, test, vi } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import type { Core } from "../src/connect.ts";
import { deleteWith } from "../src/deleteDatabase.ts";
import { NcError } from "../src/error.ts";
import type { Markers } from "../src/storageLost.ts";

/** A worker's core that answers `deleteDatabase` with `answer`, recording the requests. */
const worker = (answer: object = { ok: null }) => {
  const requests: { call: string; args: Record<string, unknown> }[] = [];
  const core: Core & { requests: typeof requests; ended: boolean } = {
    requests,
    ended: false,
    call: async (request) => {
      const { id, call, args } = decode(request) as {
        id: number;
        call: string;
        args: Record<string, unknown>;
      };
      requests.push({ call, args });
      return encode({ id, ...answer });
    },
    terminate() {
      core.ended = true;
    },
    listen() {},
  };
  return core;
};

/** Web Locks where the names in `held` are held by another tab. */
const locks = (held: string[] = []) => {
  const asked: string[] = [];
  return {
    asked,
    request: async (
      name: string,
      options: { ifAvailable?: boolean },
      callback: (lock: unknown) => Promise<void> | void,
    ) => {
      asked.push(name);
      expect(options.ifAvailable).toBe(true);
      return callback(held.includes(name) ? null : { name });
    },
  };
};

/** Markers in memory, with the databases in `names` recorded. */
const markers = (recorded: string[] = []) => {
  const names = new Set(recorded);
  const fake: Markers & { names: Set<string> } = {
    names,
    recorded: async (name) => names.has(name),
    present: async (name) => names.has(name),
    record: async (name) => {
      names.add(name);
    },
    forget: async (name) => {
      names.delete(name);
    },
  };
  return fake;
};

test("a closed database is deleted in a worker of its own, under the owner's lock, and its record is forgotten", async () => {
  const core = worker();
  const lock = locks();
  const store = markers(["notes"]);
  await deleteWith(
    { name: "notes" },
    { locks: lock, startWorker: () => core, markers: store },
  );
  expect(lock.asked).toEqual(["nocentraldb/notes"]);
  expect(core.requests).toEqual([
    {
      call: "deleteDatabase",
      args: { name: "notes", discardUnconfirmed: false },
    },
  ]);
  expect(core.ended).toBe(true);
  expect(store.names.has("notes")).toBe(false);
});

test("discardUnconfirmed reaches the core", async () => {
  const core = worker();
  await deleteWith(
    { name: "notes", discardUnconfirmed: true },
    { locks: locks(), startWorker: () => core },
  );
  expect(core.requests[0]?.args).toEqual({
    name: "notes",
    discardUnconfirmed: true,
  });
});

test("a database another tab owns is refused with invalidValue before any worker starts", async () => {
  const startWorker = vi.fn(() => worker());
  const refused = deleteWith(
    { name: "notes" },
    { locks: locks(["nocentraldb/notes"]), startWorker },
  );
  await expect(refused).rejects.toBeInstanceOf(NcError);
  await expect(refused).rejects.toMatchObject({ code: "invalidValue" });
  expect(startWorker).not.toHaveBeenCalled();
});

test("the core's refusal reaches the app with its code, and the record stays", async () => {
  const core = worker({
    error: { code: "invalidValue", message: "unconfirmed changes" },
  });
  const store = markers(["notes"]);
  const refused = deleteWith(
    { name: "notes" },
    { locks: locks(), startWorker: () => core, markers: store },
  );
  await expect(refused).rejects.toMatchObject({
    code: "invalidValue",
    message: "unconfirmed changes",
  });
  expect(core.ended).toBe(true);
  expect(store.names.has("notes")).toBe(true);
});

test("a name that breaks the browser's rule is refused before anything starts", async () => {
  const startWorker = vi.fn(() => worker());
  for (const name of ["", "Upper", "a/b", "x".repeat(65)]) {
    await expect(
      deleteWith({ name }, { locks: locks(), startWorker }),
    ).rejects.toMatchObject({ code: "invalidValue" });
  }
  expect(startWorker).not.toHaveBeenCalled();
});
