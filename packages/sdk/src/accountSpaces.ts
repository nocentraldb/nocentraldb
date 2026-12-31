// The account's spaces (NOC-1048; RFC 0010, "The account space"):
// `db.account.spaces()` reads them with the core's `account.spaces`; the
// first `subscribe` asks the core's `account.followSpaces`, and the core's
// `accountSpaces` events keep the newest list, so a later subscriber gets
// it at once. Internal: the package's entry does not reach it.

import type { Cbor } from "./cbor.ts";
import { listenersOf } from "./same.ts";

type Ask = (call: string, args: Record<string, unknown>) => Promise<Cbor>;

/** The account's spaces as `db.account.spaces()` gives them. */
export type AccountSpaceList = {
  readonly spaces: readonly {
    readonly id: string;
    readonly held: boolean;
  }[];
  readonly caughtUp: boolean;
};

/** The list the core sent, read into the SDK's type. */
const listOf = (raw: unknown): AccountSpaceList => {
  const given = (raw ?? {}) as { spaces?: unknown; caughtUp?: unknown };
  const spaces = Array.isArray(given.spaces) ? given.spaces : [];
  return {
    spaces: spaces.map((space: { id?: unknown; held?: unknown }) => ({
      id: String(space.id),
      held: space.held === true,
    })),
    caughtUp: given.caughtUp === true,
  };
};

/** The account's spaces of one database. */
export const accountSpacesOf = (ask: Ask) => {
  const listeners = listenersOf<AccountSpaceList>();
  let newest: AccountSpaceList | undefined;
  let following = false;

  const changed = (raw: unknown) => {
    newest = listOf(raw);
    listeners.deliver(newest);
  };
  const follow = () =>
    ask("account.followSpaces", {}).then(changed, () => {
      // A failed follow, or a closed database: the next subscribe asks
      // again (NOC-1102). A closed database's listeners are gone.
      following = false;
    });

  return {
    /** `db.account.spaces()`. */
    spaces: () => ({
      current: async (): Promise<AccountSpaceList> =>
        listOf(await ask("account.spaces", {})),
      subscribe: (listener: (list: AccountSpaceList) => void): (() => void) => {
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
    }),
    /** An `accountSpaces` event of the core. */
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
  };
};
