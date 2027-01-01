// The space list as a report (NOC-315; RFC 0009, "Spaces"): the first
// `db.spaces.subscribe` asks the core's `spaces.follow`, and the core's
// `spaces` events keep the newest list, so a later subscriber gets it at
// once. Internal: the package's entry does not reach it.

import type { Cbor } from "./cbor.ts";
import { listenersOf } from "./same.ts";

type Ask = (call: string, args: Record<string, unknown>) => Promise<Cbor>;

/** The follower of the space list of one database. */
export const spaceListOf = <E>(ask: Ask) => {
  const listeners = listenersOf<E[]>();
  let newest: E[] | undefined;
  let following = false;

  const changed = (raw: unknown) => {
    newest = (Array.isArray(raw) ? raw : []) as E[];
    listeners.deliver(newest);
  };
  const follow = () =>
    ask("spaces.follow", {}).then(changed, () => {
      // A failed follow, or a closed database: the next subscribe asks
      // again (NOC-1102). A closed database's listeners are gone.
      following = false;
    });

  return {
    /** Calls `listener` with the list at once, or once the core answered the first follow, and with each new list. */
    subscribe(listener: (spaces: E[]) => void): () => void {
      listeners.add(listener);
      if (!following) {
        following = true;
        void follow();
      } else if (newest !== undefined) {
        listeners.deliverTo(listener, newest);
      }
      return () => {
        listeners.delete(listener);
      };
    },
    /** A `spaces` event of the core. */
    changed,
    /** Another tab took the database over (NOC-177): its core follows no list yet. */
    reopened() {
      // While a listener is left, also after a follow that failed; and as
      // before while the page followed (NOC-1102).
      if (following || listeners.size() > 0) {
        following = true;
        void follow();
      }
    },
    /** The database closed: no listener hears anything more. */
    clear() {
      listeners.clear();
    },
  };
};
