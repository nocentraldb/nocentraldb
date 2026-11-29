// The replay of the outbox in the page (RFC 0013, "When the page goes
// away: the outbox"; NOC-655). Every open binding holds a Web Lock named
// as its entry's key, which the browser releases when the page goes away.
// A page replays an entry while it holds that lock: `nc.open` and a tab
// that takes the database over replay every entry whose lock is free, a
// page that sees another tab write an entry waits for its lock, and before
// a lease on a field, the SDK replays the field's free entries and tells
// the core the client ids of the held ones, so it does not lease them. An
// entry whose client id another writer holds, which the core refuses, or
// that cannot be read is deleted and reported in `db.durability`'s
// `droppedEdits`, with no content. Internal.

import type { Cbor } from "../cbor.ts";
import {
  encodeEntry,
  type OutboxStorage,
  type OutboxTarget,
  outboxKey,
  outboxKeys,
  outboxPrefix,
  parseEntry,
} from "./outbox.ts";

type Ask = (call: string, args: Record<string, unknown>) => Promise<Cbor>;

/** An entry of the outbox this tab could not write, and deleted. */
export interface DroppedEdit {
  readonly space: string;
  readonly collection: string;
  readonly id: string;
  readonly field: string;
  /** `clientIdTaken`: another writer held its client id; `refused`: the core refused it, with the error's `code`; `unreadable`: it could not be read. */
  readonly reason: "clientIdTaken" | "refused" | "unreadable";
  readonly code?: string;
}

/** The parts of the Web Locks API the outbox uses. */
export interface Locks {
  request<T>(
    name: string,
    options: { ifAvailable?: boolean },
    callback: (lock: unknown) => Promise<T> | T,
  ): Promise<T>;
}

/** The codes of a refusal the entry would meet again: it is dropped. Any other error leaves it for the next open. */
const REFUSED = new Set([
  "notAllowed",
  "notFound",
  "invalidValue",
  "richTextOtherAccount",
]);

/** The page's localStorage, where it has one and may use it. */
export const pageStorage = (): OutboxStorage | undefined => {
  try {
    const storage = (globalThis as { localStorage?: OutboxStorage })
      .localStorage;
    return storage ?? undefined;
  } catch {
    return undefined;
  }
};

/** The page's Web Locks, where it has them. */
export const pageLocks = (): Locks | undefined =>
  (globalThis as { navigator?: { locks?: Locks } }).navigator?.locks;

/** The outbox of the database `database`; without storage or locks, it does nothing. */
export const outboxOf = ({
  ask,
  database,
  storage,
  locks,
  dropped,
}: {
  ask: Ask;
  database: string;
  storage?: OutboxStorage | undefined;
  locks?: Locks | undefined;
  dropped: (edit: DroppedEdit) => void;
}) => {
  const on = storage !== undefined && locks !== undefined;

  /** Writes the entry `key`, whose lock this page holds. */
  const replayHeld = async (key: string) => {
    if (!storage) return;
    const value = storage.getItem(key);
    if (value === null) return;
    const parsed = parseEntry(database, key, value);
    if (parsed.kind === "later") return;
    const drop = (
      target: OutboxTarget | undefined,
      reason: DroppedEdit["reason"],
      code?: string,
    ) => {
      storage.removeItem(key);
      if (target === undefined) return;
      dropped(
        code === undefined
          ? { ...target, reason }
          : { ...target, reason, code },
      );
    };
    if (parsed.kind === "unreadable") return drop(parsed.target, "unreadable");
    const { target, client, member, update } = parsed;
    try {
      const answer = (await ask("richText.replay", {
        ...target,
        client,
        update,
        member,
      })) as { outcome?: unknown } | null;
      const outcome = answer?.outcome;
      if (outcome === "clientIdTaken") return drop(target, "clientIdTaken");
      if (outcome === "unreadable") return drop(target, "unreadable");
      // The entry may have grown meanwhile, written by its page again.
      if (storage.getItem(key) === value) storage.removeItem(key);
    } catch (error) {
      const code = (error as { code?: unknown } | null)?.code;
      if (typeof code === "string" && REFUSED.has(code)) {
        drop(target, "refused", code);
      }
    }
  };

  /** Replays `key` once its lock is free: at once, or `wait`ing for it. Answers whether another page held it. */
  const replayKey = async (key: string, wait: boolean): Promise<boolean> => {
    if (!locks) return false;
    return locks.request(
      key,
      wait ? {} : { ifAvailable: true },
      async (lock) => {
        if (lock === null) return true;
        await replayHeld(key);
        return false;
      },
    );
  };

  /** Replays the entries of `target`, or of the whole database; answers the client ids of the entries whose lock another page holds, `own` left out. */
  const replay = async (target?: OutboxTarget, own: readonly number[] = []) => {
    if (!on) return [];
    const held: number[] = [];
    for (const key of outboxKeys(storage, database, target)) {
      if (await replayKey(key, false)) {
        const client = Number(key.slice(key.lastIndexOf("/") + 1));
        if (!own.includes(client)) held.push(client);
      }
    }
    return held;
  };

  return {
    on,
    /** Replays every entry of the database whose lock is free: on open and at a takeover. */
    replayAll: async () => {
      await replay();
    },
    /** Replays the free entries of `target` before a lease on it, and answers the client ids to avoid. */
    replayField: replay,
    /** Puts `update` into the entry of `target` under `client`, synchronously; answers false when the browser refused it, and the entry written before stays. */
    keep: (
      target: OutboxTarget,
      client: number,
      member: string,
      update: Uint8Array,
    ): boolean => {
      if (!on) return false;
      try {
        storage.setItem(
          outboxKey(database, target, client),
          encodeEntry(member, update),
        );
        return true;
      } catch {
        return false;
      }
    },
    /** Deletes the entry of `target` under `client`: its write was answered. */
    forget: (target: OutboxTarget, client: number) => {
      if (!on) return;
      try {
        storage.removeItem(outboxKey(database, target, client));
      } catch {}
    },
    /** Holds the lock of the entry of `target` under `client` until the answered function is called. */
    hold: (target: OutboxTarget, client: number): (() => void) => {
      if (!on) return () => {};
      let release = () => {};
      const released = new Promise<void>((resolve) => {
        release = resolve;
      });
      void locks.request(
        outboxKey(database, target, client),
        {},
        () => released,
      );
      return release;
    },
    /** Before a write of agents' anchored edits: replays each edited field's free entries, and names the held ones' client ids in the edit as `avoid`. */
    beforeEdits: async (
      space: string,
      ops: readonly Record<string, unknown>[],
    ) => {
      if (!on) return;
      for (const op of ops) {
        const values = op.values as Record<string, unknown> | undefined;
        for (const [field, value] of Object.entries(values ?? {})) {
          const edit = (value as { $edit?: Record<string, unknown> } | null)
            ?.$edit;
          if (typeof edit !== "object" || edit === null) continue;
          const avoid = await replay({
            space,
            collection: String(op.collection),
            id: String(op.id),
            field,
          });
          if (avoid.length > 0) edit.avoid = avoid;
        }
      }
    },
    /** Replays an entry of the database that another tab writes, once that tab's page has gone; answers what stops it. */
    watch: (): (() => void) => {
      const page = globalThis as {
        addEventListener?: (
          type: string,
          listener: (e: unknown) => void,
        ) => void;
        removeEventListener?: (
          type: string,
          listener: (e: unknown) => void,
        ) => void;
      };
      if (!on || !page.addEventListener) return () => {};
      const prefix = outboxPrefix(database);
      // One wait per entry, however often its page writes it again.
      const waiting = new Set<string>();
      const seen = (event: unknown) => {
        const { key, newValue } = event as {
          key?: string | null;
          newValue?: string | null;
        };
        if (typeof key !== "string" || !key.startsWith(prefix)) return;
        if (newValue === null || waiting.has(key)) return;
        waiting.add(key);
        void replayKey(key, true)
          .catch(() => {})
          .finally(() => waiting.delete(key));
      };
      page.addEventListener("storage", seen);
      return () => page.removeEventListener?.("storage", seen);
    },
  };
};

export type Outbox = ReturnType<typeof outboxOf>;
