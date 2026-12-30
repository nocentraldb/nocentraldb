// What a listener was last given, and whether a new value is the same
// (NOC-1063). A takeover reads the space lists and runs the subscriptions
// again on the new core; a listener is called only with what differs
// from what it already has, so that one which reads the database on each
// call does not take a hidden tab's database over again and again.
// Internal: the package's entry does not reach it.

/**
 * Whether `a` and `b` are the same value as the SDK reads it: primitives,
 * dates, bytes, arrays and plain objects, compared field by field. Any
 * other object, such as a cursor, is the same only as itself.
 */
export const same = (a: unknown, b: unknown): boolean => {
  if (Object.is(a, b)) return true;
  if (typeof a !== "object" || typeof b !== "object") return false;
  if (a === null || b === null) return false;
  if (a instanceof Date || b instanceof Date) {
    return (
      a instanceof Date && b instanceof Date && a.getTime() === b.getTime()
    );
  }
  if (a instanceof Uint8Array || b instanceof Uint8Array) {
    return (
      a instanceof Uint8Array &&
      b instanceof Uint8Array &&
      a.length === b.length &&
      a.every((byte, i) => byte === b[i])
    );
  }
  if (Array.isArray(a) || Array.isArray(b)) {
    return (
      Array.isArray(a) &&
      Array.isArray(b) &&
      a.length === b.length &&
      a.every((item, i) => same(item, b[i]))
    );
  }
  if (!plain(a) || !plain(b)) return false;
  const keys = Object.keys(a);
  if (keys.length !== Object.keys(b).length) return false;
  return keys.every(
    (key) =>
      Object.hasOwn(b, key) &&
      same(
        (a as Record<string, unknown>)[key],
        (b as Record<string, unknown>)[key],
      ),
  );
};

const plain = (value: object) => {
  const prototype = Object.getPrototypeOf(value);
  return prototype === Object.prototype || prototype === null;
};

/**
 * A copy of `value` the app cannot reach, to compare a later value with:
 * a listener may sort or extend what it was given in place. Arrays, plain
 * objects, dates and bytes are copied; any other object, such as a
 * cursor, is kept as itself, as `same` compares it.
 */
export const copyOf = <T>(value: T): T => {
  if (typeof value !== "object" || value === null) return value;
  if (value instanceof Date) return new Date(value.getTime()) as T;
  if (value instanceof Uint8Array) return value.slice() as T;
  if (Array.isArray(value)) return value.map(copyOf) as T;
  if (!plain(value)) return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, item]) => [key, copyOf(item)]),
  ) as T;
};

/**
 * The listeners of a report, each with the value it was last given: a
 * value is delivered to a listener only when it differs from that one, so
 * a listener that joined late, or whose first value is still to come, is
 * never skipped.
 */
export const listenersOf = <T>(equal: (a: T, b: T) => boolean = same) => {
  const given = new Map<(value: T) => void, { value: T } | undefined>();
  const deliver = (listener: (value: T) => void, value: T, always = false) => {
    const last = given.get(listener);
    if (
      !given.has(listener) ||
      (!always && last !== undefined && equal(last.value, value))
    )
      return;
    given.set(listener, { value: copyOf(value) });
    try {
      listener(value);
    } catch {
      // The app's bug; it does not stop the other listeners.
    }
  };
  return {
    add(listener: (value: T) => void) {
      if (!given.has(listener)) given.set(listener, undefined);
    },
    delete(listener: (value: T) => void) {
      given.delete(listener);
    },
    clear() {
      given.clear();
    },
    /** How many listeners there are. */
    size: () => given.size,
    /** Gives `value` to each listener that does not have it yet; with `always`, to each listener. */
    deliver(value: T, always = false) {
      for (const listener of [...given.keys()])
        deliver(listener, value, always);
    },
    /** Gives `value` to `listener`, which subscribed: always, as a subscribe gives the current value. */
    deliverTo(listener: (value: T) => void, value: T) {
      deliver(listener, value, true);
    },
  };
};
