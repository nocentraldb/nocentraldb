// The query and object subscriptions of one database (RFC 0009,
// "Subscribe"): each re-runs its read when a fold may have changed its
// collection, once for a batch of folds, and never twice at once. A
// takeover runs every one again on the new core, and its listener is
// called only when the result differs from what it was last given
// (NOC-1063): a listener that reads the database on each call would
// otherwise take a hidden tab's database over again and again. Internal:
// the package's entry does not reach it.

import type { Fold, Subscription } from "./connectParts.ts";
import { Cursor, repoint } from "./query.ts";
import { copyOf, same } from "./same.ts";

/** The cursor of a page, when `value` is a page that has one. */
const cursorOf = (value: unknown) => {
  const cursor = (value as { cursor?: unknown } | null | undefined)?.cursor;
  return cursor instanceof Cursor ? cursor : undefined;
};

/**
 * Whether `value`, read again after a takeover, is what the listener has
 * in `given`. Two pages that differ only in their cursor are the same,
 * and the cursor the listener has is pointed at the new core's (NOC-1063).
 */
const settled = (given: unknown, value: unknown) => {
  const had = cursorOf(given);
  const got = cursorOf(value);
  if (had === undefined || got === undefined) return same(given, value);
  const page = (of: unknown) => ({ ...(of as object), cursor: undefined });
  if (!same(page(given), page(value))) return false;
  repoint(had, got);
  return true;
};

/** The subscriptions of a database that `closed` says is closed. */
export const subscriptionsOf = (closed: () => boolean) => {
  const subscriptions = new Set<Subscription>();
  let pending: Fold[] = [];

  // Runs a subscription's read; one that is asked again while it runs runs
  // once more after it, so a listener sees the newest state and never two
  // reads at once.
  const rerun = (subscription: Subscription) => {
    if (closed() || !subscriptions.has(subscription)) return;
    if (subscription.running) {
      subscription.again = true;
      return;
    }
    subscription.running = true;
    const reopened = subscription.reopened;
    subscription.reopened = false;
    subscription
      .read()
      .then((value) => {
        if (!subscriptions.has(subscription)) return;
        const given = subscription.given;
        if (reopened && given !== undefined && settled(given.value, value))
          return;
        subscription.given = { value: copyOf(value) };
        (subscription.listener as (value: unknown) => void)(value);
      })
      .catch(() => {})
      .finally(() => {
        subscription.running = false;
        if (subscription.again) {
          subscription.again = false;
          rerun(subscription);
        }
      });
  };
  // Re-runs, once, every subscription a batch of folds may have changed.
  const flush = () => {
    const folds = pending;
    pending = [];
    for (const subscription of subscriptions) {
      if (
        folds.some(
          (fold) =>
            fold.collections.includes(subscription.collection) &&
            (subscription.space === undefined ||
              subscription.space === fold.space),
        )
      ) {
        rerun(subscription);
      }
    }
  };

  return {
    /** Follows `read` of `collection`, in `spaceId` when it names one; answers what stops it. */
    follow<T>(
      collection: string,
      spaceId: string | undefined,
      read: () => Promise<T>,
      listener: (value: T) => void,
    ) {
      const subscription: Subscription = {
        collection,
        space: spaceId,
        read,
        listener,
        given: undefined,
        reopened: false,
        running: false,
        again: false,
      };
      subscriptions.add(subscription);
      rerun(subscription);
      return () => {
        subscriptions.delete(subscription);
      };
    },
    /** The core folded `folds`: the subscriptions they may have changed run again, once for the batch. */
    folded(folds: Fold[]) {
      if (pending.length === 0) queueMicrotask(flush);
      pending.push(...folds);
    },
    /** Another tab took the database over (NOC-177): every subscription runs again on the new core. */
    reopened() {
      for (const subscription of subscriptions) {
        subscription.reopened = true;
        rerun(subscription);
      }
    },
    /** The database closed. */
    clear() {
      subscriptions.clear();
    },
  };
};
