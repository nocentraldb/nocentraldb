// One tab owns a browser database, the others reach it (NOC-177; RFC 0006,
// "The browser": "One tab owns the database"; RFC 0009, "Open and close").
// A pool of OPFS access handles is exclusive, so only one tab's worker can
// open a database. The first tab to open it takes the Web Lock
// `nocentraldb/<name>` and runs the worker; every other tab queues for the
// lock and, meanwhile, sends its calls to the owner over the
// BroadcastChannel `nocentraldb/<name>`. The owner runs them through its
// worker, in order with its own, and passes every event of the core to
// every tab. When the owner closes or its tab goes away, the lock passes to
// the next tab in the queue, which starts its own worker and opens the
// database with its own options. A tab with calls that knows no owner,
// such as one that gave the database up before another tab opened it
// fresh, asks which tab owns it. Every call names the lock its tab opened
// with, and the owner refuses one whose lock differs from its own with
// `modelRefused` (NOC-716).
//
// A phone freezes a hidden tab but leaves it its lock (NOC-332), so the
// owner gives the database up when its page is hidden: it answers the calls
// it already took, tells the others, and releases the lock. A tab waits for
// the lock only while its page is visible or it has calls to send, so the
// visible tab takes over. A call that reaches a tab that no longer owns the
// database is declined, never run, and goes to the next owner. What the
// page writes as it is hidden, through a hide hook, is written before the
// database is given up: a page that goes away for good runs no next owner
// (NOC-648).
//
// What this module gives `connect` is a `Core` like the worker's: the
// bridge's bytes pass through unchanged. Internal: the package's entry
// does not reach it.

import { type Cbor, decode, encode } from "./cbor.ts";
import type { Core } from "./connect.ts";
import { NcError } from "./error.ts";
import { heldEvents } from "./heldEvents.ts";
import * as texts from "./texts.ts";

/** What a tab reaches the others with; the browser's, or a test's fakes. */
export interface Platform {
  /** The Web Locks API, as `navigator.locks` gives it. */
  locks: {
    request(
      name: string,
      options: { ifAvailable?: boolean; signal?: AbortSignal },
      callback: (lock: unknown) => Promise<void> | void,
    ): Promise<unknown>;
    /** The origin's locks; answered once the lock manager took every step this tab asked for before, such as a release. */
    query?(): Promise<unknown>;
  };
  /** A channel to every other tab of the origin, as `new BroadcastChannel(name)`. */
  channel(name: string): {
    postMessage(message: unknown): void;
    onmessage: ((event: { data: unknown }) => void) | null;
    close(): void;
  };
  /** Starts the worker that runs the core. */
  startWorker(): Core;
  /** The page's visibility: hidden from `visibilitychange` or `pagehide`, visible again on `visibilitychange` or `pageshow`. Without it, the page counts as visible. */
  page?: {
    visible(): boolean;
    onVisibility(listener: (visible: boolean) => void): void;
  };
}

/** The page's visibility for the tabs layer (NOC-332): hidden on `visibilitychange` or `pagehide`, visible again on `visibilitychange` or `pageshow`. */
export const browserPage = (): Platform["page"] => {
  if (typeof document === "undefined" || typeof window === "undefined")
    return undefined;
  const visible = () => document.visibilityState !== "hidden";
  return {
    visible,
    onVisibility: (listener) => {
      document.addEventListener("visibilitychange", () => listener(visible()));
      window.addEventListener("pagehide", () => listener(false));
      window.addEventListener("pageshow", () => listener(visible()));
    },
  };
};

/** What the tabs of one database send each other. */
type Message =
  | {
      kind: "request";
      from: string;
      to: string;
      id: number;
      bytes: Uint8Array;
      /** The lock the sending tab opened with (NOC-716); absent from a tab of an SDK before it. */
      lock?: Cbor;
    }
  | { kind: "declined"; to: string; id: number }
  | { kind: "answer"; to: string; id: number; bytes: Uint8Array }
  | { kind: "event"; bytes: Uint8Array }
  | { kind: "who" }
  | { kind: "owner"; tab: string }
  | { kind: "gone"; tab: string; yielded?: boolean };

/** How long, in milliseconds, the core of a tab whose page is hidden waits before it connects (NOC-1063). */
const HIDDEN_CONNECT_AFTER = 2000;

/** Calls that change the database or its syncing: a tab never sends one twice, since it cannot know whether a lost owner ran it. */
const CHANGES = new Set([
  "write",
  "spaces.create",
  "sync.pause",
  "sync.resume",
  "members.add",
  "members.remove",
  "members.setRole",
  "space.leave",
  "account.pair",
  "account.completePairing",
  "account.removeMember",
  "account.pairThroughRelay",
  "account.challengePairing",
  "account.acceptPairing",
]);

type Request = { id: number; call: string; args: Record<string, Cbor> };

/** A call this tab sent another tab, while it waits for the answer. */
type Sent = {
  bytes: Uint8Array;
  call: string;
  resolve: (answer: Uint8Array) => void;
  reject: (error: unknown) => void;
  /** The owner it went to; undefined while no owner is known. */
  to: string | undefined;
};

const failure = (id: number, code: string, message: string) =>
  encode({ id, error: { code, message } });

/** The core of the database `name` as this tab reaches it: its own worker while it owns the database, the owner tab's otherwise. */
export const tabCore = async (
  name: string,
  platform: Platform,
): Promise<Core> => {
  const me = crypto.randomUUID();
  const lockName = `nocentraldb/${name}`;
  const channel = platform.channel(lockName);
  // Once closed, the channel throws on postMessage, while this tab's worker
  // may still answer what it took or report an event (NOC-425): nothing is
  // posted after the close.
  let channelClosed = false;
  const post = (message: Message) => {
    if (!channelClosed) channel.postMessage(message);
  };

  // Events before `connect` listens, such as the first `relay` ask while
  // the database opens, are held for it (NOC-571).
  const events = heldEvents();
  const emit = events.emit;

  // This tab while it owns the database.
  let worker: Core | undefined;
  let release: (() => void) | undefined;
  // The request that granted this tab the lock it holds, which settles once
  // the tab let go of it.
  let granted: Promise<unknown> | undefined;
  let ownOpen: Request | undefined;
  // The URL this tab's relay function last gave its worker (NOC-496).
  let ownRelay: string | undefined;
  // Whether this tab's worker opened the database, so it takes calls now.
  let isOpen = false;
  let opened: () => void = () => {};
  let ready = new Promise<void>((resolve) => {
    opened = () => {
      isOpen = true;
      resolve();
    };
  });
  let sync: Cbor = null;
  // The account's identity this tab's own open answered (RFC 0015).
  let identity: Cbor = null;
  // How the database came to that account, as the same answer gave it
  // (NOC-586).
  let origin: Cbor = null;
  // The calls this tab's worker is answering, its own and the others'.
  const serving = new Set<Promise<unknown>>();
  // This tab is giving the database up: it takes no new call.
  let yielding = false;
  // This tab's own calls in flight, and, while a hidden tab that took the
  // database over waits for them, what checks again once one settles.
  let ownCalls = 0;
  let idle: (() => void) | undefined;
  const visible = () => platform.page?.visible() ?? true;
  /**
   * The open request `bytes` as this tab's worker gets it: while the page
   * is hidden, its core waits before it connects (NOC-1063). A hidden tab
   * that takes the database over only to answer its calls gives it up
   * again before then, and so opens no connection it would cut before
   * its hello; one that keeps it, or is shown, connects.
   */
  const openFor = (bytes: Uint8Array): Uint8Array => {
    if (visible()) return bytes;
    const request = decode(bytes) as Request;
    return encode({
      ...request,
      args: { ...request.args, connectAfter: HIDDEN_CONNECT_AFTER },
    });
  };

  // This tab while it follows another.
  let owner: string | undefined;
  let next = 0;
  const sent = new Map<number, Sent>();
  const waiting = new AbortController();
  let closed = false;
  // Why every call fails: this tab could not open the database it took over.
  let failed: NcError | undefined;
  // The open request of this tab, kept to open the database when it takes
  // over, which may come before `connect` sends it.
  let openRequest: Uint8Array | undefined;
  // The lock this tab opened with, which every call it sends names, so the
  // owner refuses a tab whose lock differs from its own (NOC-716).
  let ownLock: Cbor | undefined;
  let openGiven: () => void = () => {};
  const openSent = new Promise<void>((resolve) => {
    openGiven = resolve;
  });

  /** The newest sync status, from an answer to `open` or a `sync` event. */
  const noteSync = (bytes: Uint8Array) => {
    const message = decode(bytes) as {
      event?: string;
      status?: Cbor;
      ok?: { sync?: Cbor; identity?: Cbor; origin?: Cbor };
    };
    if (message.event === "sync") sync = message.status ?? null;
    else if (message.ok?.sync !== undefined) sync = message.ok.sync;
    if (message.ok?.identity !== undefined) identity = message.ok.identity;
    if (message.ok?.origin !== undefined) origin = message.ok.origin;
  };

  const workerEvent = (bytes: Uint8Array) => {
    noteSync(bytes);
    emit(bytes);
    // This tab's own wait for the storage (NOC-355, worker.ts) is no event
    // of the database: the other tabs do not wait for it.
    if ((decode(bytes) as { event?: string }).event === "waitingForTab") return;
    post({ kind: "event", bytes });
  };

  /** The relay this tab opened with, or the one its relay function last gave, which serves every tab while it owns the database. */
  const relayOfOwner = (): { relay?: Cbor } => {
    if (typeof ownOpen?.args.relay === "string") {
      return { relay: ownOpen.args.relay };
    }
    return ownRelay === undefined ? {} : { relay: ownRelay };
  };

  /** `call`, counted among the calls the worker is answering until it settles. */
  const track = <T>(call: Promise<T>): Promise<T> => {
    serving.add(call);
    const done = () => serving.delete(call);
    call.then(done, done);
    return call;
  };

  /** The owner's answer to another tab's call; `lock` is the one the tab opened with. */
  const serve = async (
    from: string,
    id: number,
    bytes: Uint8Array,
    lock: Cbor | undefined,
  ) => {
    await ready;
    const request = decode(bytes) as Request;
    let answer: Uint8Array;
    if (
      request.call !== "open" &&
      lock !== undefined &&
      lock !== ownOpen?.args.lock
    ) {
      // A tab that opened with another lock than this owner's, before this
      // tab owned the database: it would read and write under rules it did
      // not open with (RFC 0006, "The browser"). Not run. A request without
      // a lock comes from a tab of an SDK before NOC-716 and is served as
      // before, so an older tab keeps the service it has.
      answer = failure(request.id, "modelRefused", texts.ANOTHER_LOCK);
    } else if (request.call === "open") {
      answer =
        ownOpen?.args.lock === request.args.lock
          ? encode({
              id: request.id,
              ok: { sync, identity, origin, ...relayOfOwner() },
            })
          : failure(request.id, "modelRefused", texts.ANOTHER_LOCK);
    } else {
      answer = await track(
        (worker as Core)
          .call(bytes)
          .catch((error) =>
            failure(request.id, "storageFailed", String(error)),
          ),
      );
    }
    post({ kind: "answer", to: from, id, bytes: answer });
  };

  /** Sends the call `id` to the owner `to`, with the lock this tab opened with. */
  const sendTo = (to: string, id: number, bytes: Uint8Array) =>
    post({ kind: "request", from: me, to, id, bytes, lock: ownLock });

  /** With calls and no owner known: asks which tab owns the database, as a tab that opened it fresh never says so unasked (NOC-716), and waits for the lock meanwhile. */
  const findOwner = () => {
    post({ kind: "who" });
    queue();
  };

  /** Sends this tab's call to the owner, or holds it while none is known. */
  const send = (bytes: Uint8Array, call: string): Promise<Uint8Array> =>
    new Promise((resolve, reject) => {
      next += 1;
      const entry: Sent = { bytes, call, resolve, reject, to: owner };
      sent.set(next, entry);
      if (owner !== undefined) {
        sendTo(owner, next, bytes);
      } else {
        findOwner();
      }
    });

  /** A new owner, `tab`: a call the old one never answered goes to it again, unless it changes the database. */
  const ownerIs = (tab: string) => {
    owner = tab;
    for (const [id, entry] of sent) {
      if (
        entry.to !== undefined &&
        entry.to !== tab &&
        CHANGES.has(entry.call)
      ) {
        sent.delete(id);
        entry.reject(new NcError("storageFailed", texts.OWNER_TAB_CLOSED));
        continue;
      }
      entry.to = tab;
      if (tab === me) {
        sent.delete(id);
        if (entry.call === "open") {
          // This tab opened the database itself as it took over.
          const { id: asked } = decode(entry.bytes) as Request;
          entry.resolve(encode({ id: asked, ok: { sync, identity, origin } }));
        } else {
          (worker as Core).call(entry.bytes).then(entry.resolve, entry.reject);
        }
      } else {
        sendTo(tab, id, entry.bytes);
      }
    }
  };

  channel.onmessage = ({ data }) => {
    if (closed) return;
    const message = data as Message;
    switch (message.kind) {
      case "request":
        // Another tab calls: a hidden tab that waits for its own calls
        // gives the database up at once, as it did before (NOC-1073).
        if (idle !== undefined && message.from !== me) giveUp();
        if (worker !== undefined && !yielding)
          void serve(message.from, message.id, message.bytes, message.lock);
        else if (message.to === me)
          // Not run: the sender gives it to the next owner.
          post({ kind: "declined", to: message.from, id: message.id });
        return;
      case "declined": {
        if (message.to !== me) return;
        const entry = sent.get(message.id);
        if (entry === undefined) return;
        entry.to = undefined;
        if (owner !== undefined && worker === undefined) {
          entry.to = owner;
          sendTo(owner, message.id, entry.bytes);
        } else findOwner();
        return;
      }
      case "answer": {
        if (message.to !== me) return;
        const entry = sent.get(message.id);
        if (entry === undefined) return;
        sent.delete(message.id);
        entry.resolve(message.bytes);
        unqueueIfIdle();
        return;
      }
      case "event":
        if (worker === undefined) emit(message.bytes);
        return;
      case "who":
        // A tab giving the database up would only decline the calls.
        if (worker !== undefined && !yielding) post({ kind: "owner", tab: me });
        return;
      case "owner":
        if (worker === undefined && message.tab !== owner) ownerIs(message.tab);
        return;
      case "gone":
        if (message.yielded) {
          // It answered every call it took: the rest never ran.
          for (const entry of sent.values()) {
            if (entry.to === message.tab) entry.to = undefined;
          }
        }
        if (message.tab === owner) owner = undefined;
        if (sent.size > 0) queue();
        return;
    }
  };

  /** Starts this tab's worker as the owner; `open` is the request it opens with. */
  const own = (): Core => {
    const started = platform.startWorker();
    started.listen(workerEvent);
    worker = started;
    return started;
  };

  /** Takes the database over from an owner that went away. */
  const takeOver = async () => {
    await openSent;
    if (closed || openRequest === undefined) return;
    const started = own();
    isOpen = false;
    ready = new Promise<void>((resolve) => {
      opened = () => {
        isOpen = true;
        resolve();
      };
    });
    const answer = await started.call(openFor(openRequest.slice()));
    noteSync(answer);
    const result = decode(answer) as {
      error?: { code: string; message: string };
    };
    if (result.error) {
      // This tab cannot open the database: it gives the lock to the next.
      const error = new NcError(result.error.code, result.error.message);
      for (const entry of sent.values()) entry.reject(error);
      sent.clear();
      failed = error;
      closed = true;
      worker = undefined;
      started.terminate();
      release?.();
      return;
    }
    ownOpen = decode(openRequest) as Request;
    opened();
    post({ kind: "owner", tab: me });
    ownerIs(me);
    // Every tab re-reads what it follows from the new owner, and learns the
    // account its core answered (NOC-1070).
    const reopened = encode({
      event: "reopened",
      sync,
      identity,
      origin,
      ...relayOfOwner(),
    });
    emit(reopened);
    post({ kind: "event", bytes: reopened });
    // Taken over while hidden, for calls to send: give it up again once they are answered.
    if (!visible()) giveUpWhenIdle();
  };

  /**
   * Gives the database up once a turn of the event loop passed with none
   * of this tab's own calls in flight, after 2 s at the latest, or at once
   * when another tab calls (NOC-1073). Until then the tab's own calls run
   * in its worker, so a call it makes on the answer of the one before,
   * such as a rich-text binding's write after it renewed its lease, runs
   * in the same core instead of taking the database over again. The 2 s
   * are the wait of a core opened while hidden before it connects
   * (NOC-1063), so such a tab opens no connection either. Shown
   * meanwhile, the tab keeps it.
   */
  const giveUpWhenIdle = () => {
    const until = Date.now() + HIDDEN_CONNECT_AFTER;
    const check = () => {
      if (closed || worker === undefined || yielding || visible()) {
        idle = undefined;
        return;
      }
      if (ownCalls > 0 && Date.now() < until) return;
      idle = undefined;
      clearTimeout(latest);
      giveUp();
    };
    idle = () => setTimeout(check, 0);
    const latest = setTimeout(check, HIDDEN_CONNECT_AFTER);
    idle();
  };

  const held = (lock: unknown): Promise<void> | void => {
    if (!lock) return;
    return new Promise<void>((resolve) => {
      release = resolve;
    });
  };

  /** Requests the database's lock; once it is granted, `granted` is the request, whether the callback runs before the request returns or after. */
  const requestLock = (
    options: { ifAvailable?: boolean; signal?: AbortSignal },
    callback: (lock: unknown) => Promise<void> | void,
  ): Promise<unknown> => {
    let requested: Promise<unknown> | undefined;
    let got = false;
    requested = platform.locks.request(lockName, options, (lock) => {
      if (lock) {
        got = true;
        granted = requested;
      }
      return callback(lock);
    });
    if (got) granted = requested;
    return requested;
  };

  // This tab's wait for the lock, while it waits.
  let queued: AbortController | undefined;

  /** Waits for the lock, unless this tab owns the database or already waits: only while its page is visible or it has calls to send, so the visible tab takes over first. */
  function queue() {
    if (closed || worker !== undefined || queued !== undefined) return;
    if (!visible() && sent.size === 0) return;
    const wait = new AbortController();
    queued = wait;
    waiting.signal.addEventListener("abort", () => wait.abort());
    requestLock({ signal: wait.signal }, (lock) => {
      queued = undefined;
      const holding = held(lock);
      void takeOver();
      return holding;
    }).catch(() => {
      // Aborted: this tab closed, or was hidden with nothing to send.
      if (queued === wait) queued = undefined;
    });
  }

  /** Stops waiting for the lock while this tab is hidden and has nothing to send. */
  function unqueueIfIdle() {
    if (queued !== undefined && !visible() && sent.size === 0) {
      queued.abort();
      queued = undefined;
    }
  }

  /** Gives the database up (NOC-332): answers what this tab's worker took, tells the others, and releases the lock. With nothing in flight it does so at once, inside the hide handler, since a phone runs nothing after it once it freezes the page. */
  function giveUp() {
    if (worker === undefined || yielding) return;
    yielding = true;
    if (isOpen && serving.size === 0) return handOver();
    void (async () => {
      await ready;
      while (serving.size > 0) await Promise.allSettled([...serving]);
      handOver();
    })();
  }

  /** Tells the others this tab answered all it took, stops its worker and releases the lock. */
  function handOver() {
    const stopping = worker;
    post({ kind: "gone", tab: me, yielded: true });
    worker = undefined;
    owner = undefined;
    isOpen = false;
    ready = new Promise<void>((resolve) => {
      opened = () => {
        isOpen = true;
        resolve();
      };
    });
    stopping?.terminate();
    for (const listener of [...gaveUp]) listener();
    const releasing = release;
    release = undefined;
    yielding = false;
    releasing?.();
    queue();
  }

  const owns = await new Promise<boolean>((resolve) => {
    void requestLock({ ifAvailable: true }, (lock) => {
      resolve(Boolean(lock));
      return held(lock);
    });
  });

  if (owns) {
    own();
  } else {
    post({ kind: "who" });
    queue();
  }
  // What the page writes as it is hidden, such as a rich-text binding's
  // unwritten edits (NOC-648).
  const hooks = new Set<() => Promise<unknown>>();
  // Told when this tab gives the database up (NOC-1073).
  const gaveUp = new Set<() => void>();

  /** Hidden: the database is given up, or this tab stops waiting for it. */
  const leave = () => {
    if (closed || visible()) return;
    if (worker !== undefined) giveUp();
    else unqueueIfIdle();
  };

  /** The page is hidden: the hooks write first, and the database is given up once their calls are answered, so their calls reach this tab's worker or the owner's, not a later owner a page that goes away never runs (NOC-648). With no hook, it is given up at once. */
  const hide = () => {
    if (hooks.size === 0) return leave();
    const writes = [...hooks].map((hook) => {
      try {
        return hook();
      } catch (error) {
        return Promise.reject(error);
      }
    });
    void Promise.allSettled(writes).then(leave);
  };

  platform.page?.onVisibility((now) => {
    if (closed) return;
    if (!now) hide();
    else queue();
  });

  /** Settles once the lock this tab let go of is free (NOC-830): the request's promise settles once the tab let go, and the release reaches the lock manager in a step of its own, which a query answers only after. */
  const freed = async (request: Promise<unknown> | undefined) => {
    const ignore = () => {};
    await request?.then(ignore, ignore);
    await platform.locks.query?.().then(ignore, ignore);
  };

  let shutting: Promise<void> | undefined;
  const shutDown = (): Promise<void> => {
    if (closed) return shutting ?? Promise.resolve();
    closed = true;
    waiting.abort();
    shutting = Promise.resolve();
    if (worker !== undefined) {
      post({ kind: "gone", tab: me });
      worker.terminate();
      release?.();
      shutting = freed(granted);
    }
    for (const entry of sent.values()) {
      entry.reject(new NcError("closed", texts.DATABASE_CLOSED));
    }
    sent.clear();
    channelClosed = true;
    channel.close();
    return shutting;
  };

  /** Runs this tab's own call: in its worker while it owns the database, or through the owner. */
  const callOwn = async (bytes: Uint8Array): Promise<Uint8Array> => {
    if (failed) throw failed;
    const request = decode(bytes) as Request;
    if (request.call === "open") {
      openRequest = bytes.slice();
      ownLock = request.args.lock;
      openGiven();
    }
    if (worker !== undefined && !yielding) {
      if (
        request.call === "relay.answer" &&
        typeof request.args.relay === "string"
      ) {
        ownRelay = request.args.relay;
      }
      const answer = await track(
        worker.call(request.call === "open" ? openFor(bytes) : bytes),
      );
      if (request.call === "open") {
        noteSync(answer);
        ownOpen = request;
        opened();
      }
      return answer;
    }
    if (request.call === "close") {
      void shutDown();
      return encode({ id: request.id, ok: null });
    }
    return send(bytes, request.call);
  };

  return {
    call: async (bytes) => {
      ownCalls += 1;
      try {
        return await callOwn(bytes);
      } finally {
        ownCalls -= 1;
        idle?.();
      }
    },
    terminate: shutDown,
    listen: events.listen,
    onHide: (hook) => {
      hooks.add(hook);
      return () => hooks.delete(hook);
    },
    onGaveUp: (listener) => {
      gaveUp.add(listener);
      return () => gaveUp.delete(listener);
    },
  };
};
