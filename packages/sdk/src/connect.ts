// The implementation behind `nc.open` (NOC-176 slices 1 and 2): the worker
// that runs the core, and the database the SDK builds on any core that
// answers the bridge's protocol (crates/nocentraldb/src/bridge/mod.rs).
// Subscriptions re-run their read after the core's `folded` events, which
// name the space and collections of each fold, never values. Internal:
// the package's entry does not reach it, so it is not in the API report;
// the vitest tests pass a fake core to `connect`.

import { accountEvent, accountOf } from "./accountCalls.ts";
import { createAdHoc, lookupsOf, readObjects } from "./adHoc.ts";
import { admissionOf } from "./admission.ts";
import { readRichTextOf } from "./anchored.ts";
import { causalOf } from "./causal.ts";
import { type Cbor, decode, encode } from "./cbor.ts";
import {
  type Change,
  type Fold,
  flatten,
  randomId,
  type Subscription,
} from "./connectParts.ts";
import { type Described, valuesOf } from "./connectValues.ts";
import { equalToCore } from "./dates.ts";
import type { Db, open, Page, Space, Tx } from "./db.ts";
import { reportsOf } from "./durabilityReport.ts";
import { erasureCallsOf, signOffOf, takeBackOf } from "./eraseCalls.ts";
import { NcError } from "./error.ts";
import { lockOutOfDate } from "./lockCheck.ts";
import { browserMarkers } from "./markers.ts";
import type { Notice } from "./members.ts";
import { membersOf, ownInvitation } from "./membership.ts";
import { movesOf } from "./moves.ts";
import { onNetworkReturned } from "./networkReturned.ts";
import { checkInMemory, checkName } from "./openPlace.ts";
import { onPageHidden } from "./pageHidden.ts";
import { Cursor, queryState } from "./query.ts";
import { referencesOf } from "./references.ts";
import { relayAskOf } from "./relayAsk.ts";
import { notify, syncStatusOf } from "./reports.ts";
import { outboxOf, pageLocks, pageStorage } from "./richText/replay.ts";
import { richTextOf } from "./richText/space.ts";
import { same } from "./same.ts";
import { spaceListOf } from "./spaceList.ts";
import { spaceStatuses } from "./spaceStatuses.ts";
import { recordOps } from "./spaceTx.ts";
import { guardLoss } from "./storageLost.ts";
import type { SyncStatus } from "./sync.ts";
import { browserPage, type Platform, tabCore } from "./tabs.ts";
import * as texts from "./texts.ts";
import { startWorker } from "./workerHost.ts";

/** The core, as the SDK reaches it: one CBOR request, one CBOR answer, and the events it sends unasked. Internal; a test passes a fake. */
/** An object as the core answers it. */
type Answered = { fields: Record<string, unknown> };

/** A target of an index through a reference as the core answers it: its collection and the object. */
type Targeted = { collection: string; object: Answered };

export interface Core {
  call(request: Uint8Array): Promise<Uint8Array>;
  /** Stops the core; a promise, when there is one, settles once what it held, such as a browser tab's lock on the database, is free. */
  terminate(): void | Promise<void>;
  /** Gives the core's events, such as `{event: "folded", folds}`, to `listener`. */
  listen(listener: (event: Uint8Array) => void): void;
  /**
   * Calls `hook` when the page is hidden, before the core gives the
   * database up, and keeps the database until the calls it makes are
   * answered; answers what removes it. A browser tab's core has it
   * (tabs.ts, NOC-648); without it, the page's `visibilitychange` is used.
   */
  onHide?(hook: () => Promise<unknown>): () => void;
}

type OpenOptions = Parameters<typeof open>[0];
type Written = Awaited<ReturnType<Space["write"]>>;
type SpaceEntry = Awaited<ReturnType<Db["spaces"]["list"]>>[number];
type Id = string;

const DESCRIBE = Symbol.for("nocentraldb.model.describe");

/** Opens the database in the worker the package ships, or, when another tab owns it, through that tab (NOC-177; RFC 0006, "The browser"). */
export const connectWorker = async (options: OpenOptions): Promise<Db> => {
  checkPlace(options);
  // Before the worker starts, so that no database opens with a model its
  // lock was not built from (NOC-323; RFC 0009, "Open and close").
  const outOfDate = lockOutOfDate(options.model, options.lock);
  if (outOfDate !== undefined) throw new NcError("lockOutOfDate", outOfDate);
  // A database in memory, for an app's tests, lives in a worker of its
  // own: no OPFS, so no tab's lock and no record of it (NOC-810).
  if (options.inMemory === true) return connect(startWorker(), options);
  const name = options.name ?? "default";
  // Before the worker starts, so that a database the browser dropped is
  // refused, not opened empty in silence (NOC-445, storageLost.ts).
  return guardLoss(browserMarkers(), name, options.ifStorageLost, async () => {
    const core =
      typeof navigator !== "undefined" &&
      navigator.locks !== undefined &&
      typeof BroadcastChannel !== "undefined"
        ? await tabCore(name, {
            locks: navigator.locks as unknown as Platform["locks"],
            channel: (name) =>
              new BroadcastChannel(name) as unknown as ReturnType<
                Platform["channel"]
              >,
            startWorker,
            page: browserPage(),
          })
        : startWorker();
    return connect(core, options);
  });
};

/** Refuses what the options of `nc.open` say of where the database lives, before a core starts. */
const checkPlace = (options: OpenOptions) => {
  checkName(options.name);
  checkInMemory(options);
};

/** What the lock says of the model's collections: each field's type. */
/** Opens the database through `core`. Internal: `open` passes the worker, a test a fake. */
export const connect = async (
  core: Core,
  options: OpenOptions,
): Promise<Db> => {
  try {
    checkPlace(options);
  } catch (error) {
    core.terminate();
    throw error;
  }
  const names = new Map<object, string>();
  for (const [name, collection] of Object.entries(options.model)) {
    names.set(collection, name);
  }
  const describe = (
    options.model as { [DESCRIBE]?: () => { collections: Described } }
  )[DESCRIBE];
  const described: Described = describe ? describe().collections : {};
  // Whether the core holds rich text, as `open` answers below.
  let richText = false;
  const { values, dated } = valuesOf(described, () => richText);

  let next = 0;
  let closed = false;
  const ask = async (
    call: string,
    args: Record<string, unknown>,
  ): Promise<Cbor> => {
    if (closed) throw new NcError("closed", texts.DATABASE_CLOSED);
    next += 1;
    const answer = decode(
      await core.call(encode({ id: next, call, args })),
    ) as {
      ok?: Cbor;
      error?: {
        code: string;
        message: string;
        ids?: string[];
        fingerprint?: string;
      };
    };
    if (answer.error) {
      const { code, message, ids, fingerprint } = answer.error;
      throw new NcError(code, message, ids ?? [], fingerprint);
    }
    return answer.ok ?? null;
  };

  let opened: Cbor;
  let member: string;
  // The core's events between `open`'s answer and the handler below.
  const early: Uint8Array[] = [];
  let handle: (bytes: Uint8Array) => void = (bytes) => {
    early.push(bytes);
  };
  try {
    opened = await ask("open", {
      lock: JSON.stringify(options.lock),
      ...(options.inMemory === true
        ? { inMemory: true }
        : { name: options.name ?? "default" }),
      relay: typeof options.relay === "function" ? true : options.relay,
      pairing: options.pairing === "request" ? true : undefined,
      recover: options.recover,
      admission: options.admission ? true : undefined,
    });
    // Every event from here on is newer than the state `open` answered: a
    // `sync`, `durability` or `view` that comes before the handler below
    // exists, such as while the invitation is asked, waits for it instead
    // of being dropped (NOC-783).
    core.listen((bytes) => handle(bytes));
    // This member's id, which `db.member` gives at once (NOC-661 C). The
    // invitation call answers it in every tab, the owner's and the others'.
    member = ((await ask("invitation", {})) as { member?: string } | null)
      ?.member as string;
  } catch (error) {
    core.terminate();
    throw error;
  }

  // The newest sync status the core sent: at open, then in its `sync`
  // events, so that `db.sync.current()` answers at once.
  // The relay that serves this database: this tab's option, or, when
  // another tab owns the database, that tab's (NOC-177).
  let relay =
    (opened as { relay?: string } | null)?.relay ??
    (typeof options.relay === "string" ? options.relay : undefined);
  // Whether this core holds rich text (NOC-538, Q5).
  richText = (opened as { richText?: boolean } | null)?.richText === true;
  let rawSync = (opened as { sync?: unknown } | null)?.sync;
  let sync = syncStatusOf(rawSync, relay);
  // The page's `online`, or the page becoming visible again, reconnects
  // at once (NOC-757).
  const stopNetwork = options.relay
    ? onNetworkReturned(() => ask("sync.networkReturned", {}))
    : () => {};
  const reports = reportsOf(
    ask,
    (opened ?? {}) as { durability?: unknown; view?: unknown },
    options.persistentStorage,
  );
  // The outbox in the page (RFC 0013, "When the page goes away: the
  // outbox"; NOC-655): replayed before the open resolves and at a takeover.
  // A database in memory keeps no outbox: what the page held goes with it.
  const outbox = outboxOf({
    ask,
    database: options.name ?? "default",
    storage: options.inMemory === true ? undefined : pageStorage(),
    locks: options.inMemory === true ? undefined : pageLocks(),
    dropped: reports.dropped,
  });
  let replayed = outbox.replayAll().catch(() => {});
  const stopWatch = outbox.watch();
  const syncListeners = new Set<(status: SyncStatus) => void>();
  const spaceList = spaceListOf<SpaceEntry>(ask);
  // Who waits for the next sync status: `db.sync.confirmed`.
  const syncWaiters = new Set<{
    resolve: () => void;
    reject: (error: unknown) => void;
  }>();
  const nextSync = () => {
    let waiter!: { resolve: () => void; reject: (error: unknown) => void };
    const promise = new Promise<void>((resolve, reject) => {
      waiter = { resolve, reject };
    });
    syncWaiters.add(waiter);
    return { promise, cancel: () => syncWaiters.delete(waiter) };
  };
  const synced = (raw: unknown) => {
    rawSync = raw;
    sync = syncStatusOf(raw, relay);
    notify(syncListeners, sync);
    for (const waiter of [...syncWaiters]) {
      syncWaiters.delete(waiter);
      waiter.resolve();
    }
  };
  const isConfirmed = async (change: string) =>
    (await ask("sync.isConfirmed", { change })) === true;

  const statuses = spaceStatuses();
  /** A handle of the space `id`, with its status, which the core follows from now on. */
  const read = readObjects();
  const handleOf = async (id: Id): Promise<Space> => {
    statuses.answered(id, await ask("space.status", { space: id }));
    return space(id);
  };

  const account = accountOf(ask, opened);
  const admitted = admissionOf(ask, options.admission);
  // The app's relay function: the status names the relay it last gave.
  const relayAsked = relayAskOf(
    ask,
    typeof options.relay === "function" ? options.relay : undefined,
    (url) => {
      relay = url;
      sync = syncStatusOf(rawSync, relay);
      notify(syncListeners, sync);
    },
  );
  // The identity of this database, which its cursors carry.
  const identity = {};
  const subscriptions = new Set<Subscription>();
  const changeListeners = new Set<(change: Change) => void>();
  // Told when another worker took the database over (NOC-647).
  const reopenListeners = new Set<() => void>();
  let pending: Fold[] = [];
  const heard = (bytes: Uint8Array) => {
    if (closed) return;
    const message = decode(bytes) as {
      event?: string;
      folds?: Fold[];
      status?: unknown;
    };
    if (message.event === "sync") return synced(message.status);
    if (accountEvent(account, message)) return;
    if (message.event === "admission") return admitted(message);
    if (message.event === "relay") return relayAsked(message);
    if (message.event === "durability") {
      reports.durabilityChanged(
        (message as { durability?: unknown }).durability,
      );
      return;
    }
    if (message.event === "waitingForTab") {
      reports.waitingChanged(
        (message as { waiting?: unknown }).waiting === true,
      );
      return;
    }
    if (message.event === "view") {
      reports.viewChanged((message as { view?: unknown }).view);
      return;
    }
    if (message.event === "spaces") {
      spaceList.changed((message as { spaces?: unknown }).spaces);
      return;
    }
    if (message.event === "spaceStatus") {
      statuses.changed((message as { space: Id }).space, message.status);
      return;
    }
    if (message.event === "reopened") {
      // Another tab took the database over (NOC-177): its core follows no
      // space yet and its reads may differ, so everything is read again.
      relay = (message as { relay?: string }).relay;
      synced((message as { sync?: unknown }).sync);
      for (const id of statuses.ids()) {
        ask("space.status", { space: id }).then(
          (raw) => statuses.changed(id, raw),
          () => {},
        );
      }
      spaceList.reopened();
      reports.reopened();
      for (const subscription of subscriptions) {
        subscription.reopened = true;
        rerun(subscription);
      }
      replayed = outbox.replayAll().catch(() => {});
      for (const listener of [...reopenListeners]) listener();
      return;
    }
    if (message.event !== "folded" || !message.folds) return;
    for (const fold of message.folds) {
      for (const changed of fold.changes ?? []) {
        const change: Change = {
          space: fold.space,
          collection: changed.collection,
          ids: changed.ids,
          origin: changed.origin,
        };
        for (const listener of [...changeListeners]) {
          try {
            listener(change);
          } catch {
            // A listener that throws loses this change, and the others
            // still get it.
          }
        }
      }
    }
    if (pending.length === 0) queueMicrotask(flush);
    pending.push(...message.folds);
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
  // Runs a subscription's read; one that is asked again while it runs runs
  // once more after it, so a listener sees the newest state and never two
  // reads at once.
  const rerun = (subscription: Subscription) => {
    if (closed || !subscriptions.has(subscription)) return;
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
        if (reopened && given !== undefined && same(given.value, value)) return;
        subscription.given = { value };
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
  const follow = <T>(
    collection: string,
    spaceId: string | undefined,
    read: () => Promise<T>,
    listener: (value: T) => void,
  ) => {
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
  };

  /** A page of `query`, in `spaceId` when it names one. */
  const find = async <T>(query: object, spaceId?: string): Promise<Page<T>> => {
    if (closed) throw new NcError("closed", texts.DATABASE_CLOSED);
    const state = queryState(query);
    if (state === undefined) {
      throw new NcError("invalidValue", texts.NOT_AQUERY_START_ONE);
    }
    const asked: Record<string, unknown> = {
      collection: nameOf(state.collection),
      index: state.index,
    };
    if (state.equal !== undefined) {
      asked.equal = state.equal.map((v) =>
        typeof v === "string" ? v.normalize("NFC") : equalToCore(v),
      );
    }
    if (state.take !== undefined) asked.take = state.take;
    if (state.after !== undefined) {
      const handle =
        state.after instanceof Cursor
          ? state.after.handleIn(identity)
          : undefined;
      if (handle === undefined) {
        throw new NcError(
          "cursorOfAnotherModel",
          texts.CURSOR_OF_ANOTHER_DATABASE,
        );
      }
      asked.after = handle;
    }
    const args: Record<string, unknown> = { query: asked };
    if (spaceId !== undefined) args.space = spaceId;
    const answer = (await ask("find", args)) as {
      items: (Answered & { $targets?: Record<string, Targeted> })[];
      cursor: number | null;
      hasMore: boolean;
    };
    /** An object as `space.get` reads it in its own collection. */
    const readIn = (collection: string, object: Answered) =>
      read.remember(dated(collection, flatten(object)), collection);
    return {
      items: answer.items.map(({ $targets, ...item }) => {
        const object = readIn(asked.collection as string, item);
        // An index through a reference: each target as space.get reads it
        // in its own space (RFC 0018, "The form").
        if ($targets === undefined) return object;
        const targets = Object.fromEntries(
          Object.entries($targets).map(([name, target]) => [
            name,
            readIn(target.collection, target.object),
          ]),
        );
        return Object.assign(object, { $targets: targets });
      }) as T[],
      cursor:
        answer.cursor === null
          ? undefined
          : new Cursor(identity, answer.cursor),
      hasMore: answer.hasMore,
    };
  };

  /** The collection a query reads. */
  const collectionOf = (query: object): string => {
    const state = queryState(query);
    if (state === undefined) {
      throw new NcError("invalidValue", texts.NOT_AQUERY_START_ONE);
    }
    return nameOf(state.collection);
  };

  const nameOf = (collection: object): string => {
    const name = names.get(collection);
    if (name === undefined) {
      throw new NcError("notFound", texts.NO_SUCH_COLLECTION);
    }
    return name;
  };

  const space = (id: Id): Space => {
    const send = async (ops: Record<string, unknown>[]): Promise<Written> => {
      await outbox.beforeEdits(id, ops);
      return (await ask("write", { space: id, ops })) as unknown as Written;
    };
    const write = async (record: (tx: Tx) => void): Promise<Written> => {
      if (closed) throw new NcError("closed", texts.DATABASE_CLOSED);
      return send(
        recordOps(
          record,
          nameOf,
          (name, written) => values(name, written, id),
          randomId,
        ),
      );
    };
    return {
      id,
      write,
      create: (collection, written) =>
        write((tx) => void tx.create(collection, written)),
      update: (collection, object, written) =>
        write((tx) => tx.update(collection, object, written)),
      delete: (collection, object) =>
        write((tx) => tx.delete(collection, object)),
      restore: (collection, object) =>
        write((tx) => tx.restore(collection, object)),
      members: membersOf(ask, id),
      richText: richTextOf(
        ask,
        id,
        nameOf,
        options.lock,
        () => richText,
        (l) => {
          changeListeners.add(l);
          return () => changeListeners.delete(l);
        },
        (l) => {
          reopenListeners.add(l);
          return () => reopenListeners.delete(l);
        },
        (hook) => (core.onHide ? core.onHide(hook) : onPageHidden(hook)),
        outbox,
        () => replayed,
      ),
      readRichText: readRichTextOf(ask, id, nameOf, () => richText),
      ...lookupsOf(ask, id),
      ...movesOf(ask, read, id, dated),
      ...causalOf(ask, id),
      references: referencesOf(ask, id),
      leave: async () =>
        (await ask("space.leave", { space: id })) as unknown as {
          readonly notice: Notice;
        },
      erasures: {
        list: async () =>
          (await ask("erasures.list", { space: id })) as unknown as Awaited<
            ReturnType<Space["erasures"]["list"]>
          >,
        takeBack: takeBackOf(ask, id),
      },
      status: statuses.reportOf(id, () => closed),
      get: (collection, object) => get(id, collection, object) as never,
      find: (query) => find(query, id),
      subscribe: ((
        first: object,
        second: unknown,
        third?: (object: unknown) => void,
      ) => {
        if (queryState(first) !== undefined) {
          const listener = second as (page: Page<unknown>) => void;
          return follow(
            collectionOf(first),
            id,
            () => find(first, id),
            listener,
          );
        }
        const object = second as string;
        const listener = third as (object: unknown) => void;
        return follow(
          nameOf(first),
          id,
          () => get(id, first, object),
          listener,
        );
      }) as Space["subscribe"],
    };
  };

  const get = async (spaceId: Id, collection: object, object: Id) => {
    if (closed) throw new NcError("closed", texts.DATABASE_CLOSED);
    const answer = (await ask("get", {
      space: spaceId,
      collection: nameOf(collection),
      id: object,
    })) as { fields: Record<string, unknown> } | null;
    return answer === null
      ? undefined
      : read.remember(
          dated(nameOf(collection), flatten(answer)),
          nameOf(collection),
        );
  };

  // Everything the handler calls exists now: it takes the events since
  // `open`'s answer, then every later one.
  handle = heard;
  for (const bytes of early.splice(0)) heard(bytes);
  reports.listening();
  // Every entry of the outbox is written before anything reads (NOC-655).
  if (outbox.on) await replayed;
  return {
    spaces: {
      create: async () => handleOf((await ask("spaces.create", {})) as string),
      get: async (id) =>
        handleOf((await ask("spaces.get", { space: id })) as string),
      list: async () =>
        (await ask("spaces.list", {})) as unknown as SpaceEntry[],
      subscribe: (listener) =>
        closed ? () => {} : spaceList.subscribe(listener),
      createAdHoc: async (options) => {
        const answer = await createAdHoc(ask, read, options);
        return { ...answer, space: await handleOf(answer.space) };
      },
    },
    find: (query) => find(query),
    changes: {
      subscribe: (listener) => {
        changeListeners.add(listener);
        return () => {
          changeListeners.delete(listener);
        };
      },
    },
    subscribe: (query, listener) =>
      follow(
        collectionOf(query),
        undefined,
        () => find<never>(query),
        listener,
      ),
    invitation: async () => ownInvitation(await ask("invitation", {})),
    member,
    sync: {
      current: () => sync,
      subscribe: (listener) => {
        syncListeners.add(listener);
        listener(sync);
        return () => {
          syncListeners.delete(listener);
        };
      },
      pause: async () => {
        await ask("sync.pause", {});
      },
      resume: async () => {
        await ask("sync.resume", {});
      },
      isConfirmed,
      // A confirmation lowers `unconfirmed`, so it arrives as a sync
      // status: wait for the next one, registered before asking, so none
      // slips between the answer and the wait.
      confirmed: async (change) => {
        for (;;) {
          const next = nextSync();
          let held: boolean;
          try {
            held = await isConfirmed(change);
          } catch (error) {
            next.cancel();
            throw error;
          }
          if (held) {
            next.cancel();
            return;
          }
          await next.promise;
        }
      },
    },
    account: Object.assign(account, { signOff: signOffOf(ask) }),
    ...erasureCallsOf(ask, read),
    durability: reports.durability,
    view: reports.view,
    close: async () => {
      if (closed) return;
      try {
        await ask("close", {});
      } finally {
        closed = true;
        stopNetwork();
        stopWatch();
        subscriptions.clear();
        changeListeners.clear();
        reopenListeners.clear();
        syncListeners.clear();
        spaceList.clear();
        reports.clear();
        statuses.clear();
        for (const waiter of syncWaiters) {
          waiter.reject(new NcError("closed", texts.DATABASE_CLOSED));
        }
        syncWaiters.clear();
        // Resolves once the database's lock is free, so another tab may
        // delete it at once (NOC-830).
        await core.terminate();
      }
    },
  };
};
