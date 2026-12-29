// Each space's newest status, when it came, and who follows it, shared by
// every handle of the space (RFC 0009, "Sync and status"; NOC-176): the
// core answers `space.status` with it, and sends a `spaceStatus` event
// whenever it changes. A provisional erasure's age growing with the clock
// is no change (NOC-742), so `current()` adds the time since the status
// came. Internal: `connect` keeps one per database.

import type { Space } from "./db.ts";
import { agedBy, spaceStatusOf } from "./reports.ts";
import { listenersOf, same } from "./same.ts";
import type { SpaceStatus } from "./status.ts";

type Id = string;

/** Whether two statuses are the same report: a provisional erasure's age growing with the clock is no change (NOC-742). */
const sameStatus = (a: SpaceStatus, b: SpaceStatus) =>
  same(withoutAges(a), withoutAges(b));
const withoutAges = (status: SpaceStatus) => ({
  ...status,
  provisionalErasures: status.provisionalErasures.map(
    ({ age: _, ...erasure }) => erasure,
  ),
});

/** The statuses of the spaces a database has handles of. */
export const spaceStatuses = () => {
  const entries = new Map<
    Id,
    {
      status: SpaceStatus;
      at: number;
      listeners: ReturnType<typeof listenersOf<SpaceStatus>>;
    }
  >();
  return {
    /** Keeps the status the core answered `space.status` with for `id`. */
    answered(id: Id, raw: unknown) {
      const entry = entries.get(id);
      if (entry === undefined) {
        entries.set(id, {
          status: spaceStatusOf(raw),
          at: Date.now(),
          listeners: listenersOf<SpaceStatus>(sameStatus),
        });
      } else {
        entry.status = spaceStatusOf(raw);
        entry.at = Date.now();
      }
    },
    /** A `spaceStatus` event of `id`: keeps the status and calls its listeners. `reasked` when a takeover asked the new core for it: then only the listeners whose last status differs are called (NOC-1063). */
    changed(id: Id, raw: unknown, reasked = false) {
      const entry = entries.get(id);
      if (entry === undefined) return;
      entry.status = spaceStatusOf(raw);
      entry.at = Date.now();
      entry.listeners.deliver(entry.status, !reasked);
    },
    /** The spaces with a status, to ask the core again after a reopen. */
    ids: () => [...entries.keys()],
    /** `space.status` of `id`; `closed` says whether the database is closed. */
    reportOf: (id: Id, closed: () => boolean): Space["status"] => ({
      current: () => {
        const { status, at } = entries.get(id) as {
          status: SpaceStatus;
          at: number;
        };
        return agedBy(status, Date.now() - at);
      },
      subscribe: (listener) => {
        const entry = entries.get(id);
        if (entry === undefined || closed()) return () => {};
        entry.listeners.add(listener);
        entry.listeners.deliverTo(listener, entry.status);
        return () => {
          entry.listeners.delete(listener);
        };
      },
    }),
    /** Stops every listener, as the database closes. */
    clear() {
      for (const entry of entries.values()) entry.listeners.clear();
    },
  };
};
