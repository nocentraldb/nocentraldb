// Stored files in the TypeScript SDK (RFC 0009, "Files"; RFC 0022, "On a
// member"; NOC-853, part 1): `space.files` and `db.files` over the
// bridge's `files.*` calls (crates/nocentraldb/src/bridge/files.rs).
//
// A stored file reaches the app as an `NcStoredFile`, `{ id, name?, type,
// size }`, frozen. Its reference, which holds the file's key, stays in
// the core: the SDK keeps the space the file belongs to beside the object,
// and the core finds the file by its space and id through the database.
// A file read in one tab therefore names the same file after a reload or
// in the tab that takes the database over. Internal, split from
// connect.ts; the package's entry reaches only the types.

import { NcError } from "./error.ts";
import { type Failure, ncError } from "./failure.ts";
import { listenersOf } from "./same.ts";
import * as texts from "./texts.ts";

type Ask = (call: string, args: Record<string, unknown>) => Promise<unknown>;
type Stop = () => void;

/** A stored file, as a read gives it, `space.files.add` returns it and a write of an `nc.file()` field takes it: its id, its name if it has one, its media type and its length in bytes (RFC 0009, "Files"). Its key stays inside the SDK, which finds the file through a field that refers to it, so a file read before a reload, or in another tab, names the same file. A file no field refers to any longer, because another page or device replaced or cleared it, or its object moved, is refused with `invalidValue`: read it again. A file this page added, replaced or cleared can be written back, as an undo does. */
export interface NcStoredFile {
  /** The file id, 64 lowercase hexadecimal digits. */
  readonly id: string;
  /** The file's name as the app gave it, such as `"receipt.pdf"`. */
  readonly name?: string;
  /** The file's media type, `"application/octet-stream"` when the app gave none. */
  readonly type: string;
  /** The file's length in bytes. */
  readonly size: number;
}

/** The state of a stored file on this member (RFC 0022, "What a member sees before the bytes arrive"): `"here"` local; `"remote"` not held; `"fetching"` loading; `"waiting"` the relay does not hold it yet; `"erased"` an erasure destroyed it; `"damaged"` its bytes do not open with its reference. */
export type NcFileState =
  | "here"
  | "remote"
  | "fetching"
  | "waiting"
  | "erased"
  | "damaged";

/** What `space.files.info` gives the app's cache (RFC 0009, "Files"): the file's size, whether this device holds it whole, and when this device last opened it, which never leaves the device. */
export interface NcFileInfo {
  readonly size: number;
  readonly local: boolean;
  readonly lastOpened?: Date;
}

/** A load of a stored file that finished or failed, as `db.files.subscribe` reports it: the space, the file and its state after the load, `"here"` or `"damaged"`. */
export interface NcFileEvent {
  readonly space: string;
  readonly file: NcStoredFile;
  readonly state: NcFileState;
}

/** A stored file opened with `space.files.open`: its state, its size, the bytes received while it is `"fetching"`, the member whose change carried it when it is `"damaged"`, and, once it is `"here"`, its bytes, each chunk checked against the file's reference. Reading the bytes of a file that is not here fails with `fileNotLocal`; bytes that do not open with its reference with `fileDamaged`. */
interface OpenedFile {
  readonly state: NcFileState;
  readonly size: number;
  readonly received?: number;
  readonly author?: string;
  bytes(): Promise<Uint8Array>;
  blob(): Promise<Blob>;
  stream(): ReadableStream<Uint8Array>;
}

/** The stored files of one space, `space.files` (RFC 0009, "Files"). */
export interface SpaceFiles {
  /** Seals a stored file into this member's file store and returns it to set in a write; it is local on this device at once and needs no relay. A `Blob`, such as the `File` a person picked, is read part by part, so the page never holds the whole file. `type` is `"application/octet-stream"` when left out. A file above 1 GiB is refused with `fileTooLarge` before anything is written; a file no write sets is never uploaded and is deleted when the database closes. In a browser the file is kept in the origin private file system (OPFS), and a quota too small for it fails with `storageFull`. In a browser, a file above `fileCacheLimit`, 100 MiB by default, is not kept: it is sealed and uploaded part by part as it is read, read twice from the `Blob`, and the file is returned once the relay committed it; it then reads `"remote"` here and opens with `save`. That needs the relay: offline it fails with `unavailable`, as when the upload breaks and does not resume; a commit refused for the quota fails with `fileQuota`; a `Blob` whose bytes changed between the readings fails with `invalidValue`. Nothing is written then, and a closed tab ends the upload. Write such a file right after `add` resolves: until stored files can be deleted, one above the limit that no write sets stays on the relay and counts against the quota. */
  add(
    bytes: Uint8Array | Blob,
    options?: { name?: string; type?: string },
  ): Promise<NcStoredFile>;
  /** The file's state on this member, from its copy, without waiting for the network, and, once it is here, its bytes. */
  open(file: NcStoredFile): Promise<OpenedFile>;
  /** Loads the file if this device does not hold it, and resolves once it is local; the SDK never deletes it on its own then. Other calls go on while it waits; closing the database ends it with `closed`. While the relay does not hold it, it reads `"waiting"` and `keep` waits on. A database opened without a relay fails with `unavailable` for a file it does not hold; bytes that do not open with the file's reference fail with `fileDamaged`. In a browser, a file above `fileCacheLimit` that this device does not hold fails with `notCacheable`: the app opens it with `save`. */
  keep(file: NcStoredFile): Promise<void>;
  /** Deletes this device's copy of the file; the reference and every other field stay, and `keep` loads it again. A file whose upload the relay has not committed fails with `notAllowed`: its copy is the only one. */
  release(file: NcStoredFile): Promise<void>;
  /** What the app's cache needs of the file: its size, whether it is local, and when this device last opened it. */
  info(file: NcStoredFile): Promise<NcFileInfo>;
  /** Decrypts the file into `sink`, such as a stream from a save dialog: from the store when it is local, otherwise downloaded and written as it arrives, each chunk checked before it is written, and never kept on this device. Offline, a file that is not local fails with `unavailable`; a download that breaks fails with `unavailable` after the chunks before, and the sink is aborted. */
  save(file: NcStoredFile, sink: WritableStream<Uint8Array>): Promise<void>;
  /** Calls `listener` with the file's state at once, and again whenever it changes, until the returned function is called. A file the core cannot name, such as one another device replaced since it was read, is not followed, and `listener` is never called: read the file again. */
  subscribe(file: NcStoredFile, listener: (state: NcFileState) => void): Stop;
}

/** The stored files of every space of the database, `db.files` (RFC 0009, "Files"). */
export interface DbFiles {
  /** The bytes of every stored file local on this device. */
  localSize(): Promise<number>;
  /** Calls `listener` for each load of a stored file that finishes or fails from now on, in every space, until the returned function is called. */
  subscribe(listener: (event: NcFileEvent) => void): Stop;
}

/** The page's document, as far as its visibility goes. */
type VisiblePage = {
  visibilityState?: string;
  addEventListener(type: string, listener: () => void): void;
  removeEventListener(type: string, listener: () => void): void;
};

/** Whether the page is hidden; outside a page, such as in Node.js, it never is. */
const hidden = () =>
  (globalThis as { document?: VisiblePage }).document?.visibilityState ===
  "hidden";

/** The space of each file the SDK gave out. */
const spaces = new WeakMap<NcStoredFile, string>();

/** The file the core sent as `{ $file, space, size, type, name? }`, or `undefined` for anything else. */
export const storedFileOf = (raw: unknown): NcStoredFile | undefined => {
  if (typeof raw !== "object" || raw === null) return undefined;
  const { $file, space, size, type, name } = raw as Record<string, unknown>;
  if (typeof $file !== "string" || typeof space !== "string") return undefined;
  const file: NcStoredFile = Object.freeze({
    id: $file,
    ...(typeof name === "string" ? { name } : {}),
    type: typeof type === "string" ? type : "application/octet-stream",
    size: Number(size ?? 0),
  });
  spaces.set(file, space);
  return file;
};

/** `file` as the core takes it, `{ $file, space }`, or `undefined` for a value the SDK did not give out as a stored file. */
export const storedFileToCore = (
  file: unknown,
): { $file: string; space: string } | undefined => {
  if (typeof file !== "object" || file === null) return undefined;
  const space = spaces.get(file as NcStoredFile);
  return space === undefined
    ? undefined
    : { $file: (file as NcStoredFile).id, space };
};

/** How much of a `Blob` `add` reads at a time. */
const PART = 1024 * 1024;

/** The state the core sent, as `open` gives it. */
const stateOf = (raw: unknown) => {
  const given = (raw ?? {}) as Record<string, unknown>;
  return {
    state: (given.state ?? "remote") as NcFileState,
    size: Number(given.size ?? 0),
    ...(typeof given.received === "number" ? { received: given.received } : {}),
    ...(typeof given.author === "string" ? { author: given.author } : {}),
  };
};

/** The stored-file calls of one database, over `ask`. */
export const filesOf = (asked: Ask, closed: () => boolean) => {
  // A call that waits for the network answers {later: n} at once, and its
  // result follows as the event {event: "fileLater", later: n, ok | error}
  // (crates/nocentraldb/src/bridge/file_jobs.rs).
  type Later = { later?: number; ok?: unknown; error?: Failure };
  type Waiter = {
    resolve: (value: unknown) => void;
    reject: (e: unknown) => void;
    call: string;
    args: Record<string, unknown>;
  };
  const waiting = new Map<number, Waiter>();
  const early = new Map<number, Later>();
  const settle = ({ resolve, reject }: Waiter, result: Later) =>
    result.error === undefined
      ? resolve(result.ok ?? null)
      : reject(ncError(result.error));
  // Counts takeovers: a save or an addition begun before one runs in an old
  // core whose handles the new core does not know.
  let generation = 0;
  const takenOver = () =>
    new NcError("unavailable", texts.SAVE_ENDED_BY_TAKEOVER);
  // Keeps that waited when a takeover came while the page was hidden: they
  // are asked again once it is visible, so that a hidden tab never takes
  // the database over just to ask again: a tab waits for the database only
  // while it is visible or has calls to send (RFC 0006, "The browser").
  const deferred: Waiter[] = [];
  // Blob additions that a takeover ended while the page was hidden: they
  // begin again once it is visible, for the same reason.
  const restarts: (() => void)[] = [];
  /** Resolves now if the page is visible, else once it is or the database closes. */
  const visible = () =>
    hidden()
      ? new Promise<void>((resolve) => {
          restarts.push(resolve);
          askAgainWhenVisible();
        })
      : Promise.resolve();
  const ask = async (call: string, args: Record<string, unknown>) => {
    const answer = await asked(call, args);
    const later =
      typeof answer === "object" &&
      answer !== null &&
      !(answer instanceof Uint8Array)
        ? (answer as { later?: unknown }).later
        : undefined;
    if (typeof later !== "number") return answer;
    return new Promise<unknown>((resolve, reject) => {
      const result = early.get(later);
      early.delete(later);
      const waiter = { resolve, reject, call, args };
      if (result === undefined) waiting.set(later, waiter);
      else settle(waiter, result);
    });
  };

  /** The listeners of each followed file, by space and id. */
  const followers = new Map<
    string,
    {
      space: string;
      file: NcStoredFile;
      listeners: ReturnType<typeof listenersOf<NcFileState>>;
    }
  >();
  const loadListeners = new Set<(event: NcFileEvent) => void>();
  let following = false;

  const sent = (file: NcStoredFile) => {
    const core = storedFileToCore(file);
    if (core === undefined) {
      throw new NcError("invalidValue", texts.STORED_FILE_NOT_GIVEN_OUT);
    }
    return core;
  };
  const on = (space: string, file: NcStoredFile) => ({
    space,
    file: sent(file),
  });

  /** A reader's bytes, handed out as the core reads them. */
  const streamOf = (
    open: () => Promise<unknown>,
  ): ReadableStream<Uint8Array> => {
    let reader: unknown;
    return new ReadableStream<Uint8Array>({
      pull: async (controller) => {
        reader ??= await open();
        const chunk = await ask("files.readerNext", { reader });
        if (chunk instanceof Uint8Array) controller.enqueue(chunk);
        else controller.close();
      },
      cancel: async () => {
        if (reader !== undefined) await ask("files.readerClose", { reader });
      },
    });
  };

  const space = (id: string): SpaceFiles => ({
    add: async (
      bytes: Uint8Array | Blob,
      options?: { name?: string; type?: string },
    ): Promise<NcStoredFile> => {
      if (closed()) throw new NcError("closed", texts.DATABASE_CLOSED);
      const meta = {
        ...(options?.name !== undefined ? { name: options.name } : {}),
        ...(options?.type !== undefined ? { type: options.type } : {}),
      };
      if (bytes instanceof Uint8Array) {
        return storedFileOf(
          await ask("files.add", { space: id, bytes, ...meta }),
        ) as NcStoredFile;
      }
      // A takeover ends the addition in the old core: it begins again
      // from the Blob in the new one.
      for (;;) {
        // Read after addBegin's answer: an answer after a takeover is the
        // new core's, since an old core's answer comes before `reopened`.
        let begun = generation;
        let adding: unknown;
        try {
          const answer = await ask("files.addBegin", {
            space: id,
            size: bytes.size,
          });
          begun = generation;
          // Above the cache limit the core reads the Blob twice: the first
          // time to learn the file's id, the second to upload each part as
          // it is sealed, with no copy in the browser's storage.
          const twice =
            typeof answer === "object" &&
            answer !== null &&
            !(answer instanceof Uint8Array) &&
            (answer as { passes?: unknown }).passes === 2;
          adding = twice ? (answer as { adding?: unknown }).adding : answer;
          const send = async () => {
            for (let at = 0; at < bytes.size; at += PART) {
              if (begun !== generation) break;
              const part = new Uint8Array(
                await bytes.slice(at, at + PART).arrayBuffer(),
              );
              await ask("files.addPart", { adding, bytes: part });
            }
          };
          await send();
          if (twice && begun === generation) {
            await ask("files.addSecond", { adding });
            await send();
          }
          if (begun !== generation) {
            await visible();
            continue;
          }
          return storedFileOf(
            await ask("files.add", { space: id, adding, ...meta }),
          ) as NcStoredFile;
        } catch (error) {
          if (begun !== generation) {
            await visible();
            continue;
          }
          if (adding !== undefined) {
            await ask("files.addAbort", { adding }).catch(() => {});
          }
          throw error;
        }
      }
    },
    open: async (file: NcStoredFile): Promise<OpenedFile> => {
      const state = stateOf(await ask("files.open", on(id, file)));
      const bytes = async () =>
        (await ask("files.read", on(id, file))) as Uint8Array;
      return {
        ...state,
        bytes,
        blob: async () =>
          new Blob([(await bytes()) as Uint8Array<ArrayBuffer>], {
            type: file.type,
          }),
        stream: () => streamOf(() => ask("files.readerOpen", on(id, file))),
      };
    },
    keep: async (file: NcStoredFile): Promise<void> => {
      await ask("files.keep", on(id, file));
    },
    release: async (file: NcStoredFile): Promise<void> => {
      await ask("files.release", on(id, file));
    },
    info: async (file: NcStoredFile): Promise<NcFileInfo> => {
      const info = (await ask("files.info", on(id, file))) as Record<
        string,
        unknown
      >;
      return {
        size: Number(info.size ?? 0),
        local: info.local === true,
        ...(typeof info.lastOpened === "number"
          ? { lastOpened: new Date(info.lastOpened) }
          : {}),
      };
    },
    save: async (
      file: NcStoredFile,
      sink: WritableStream<Uint8Array>,
    ): Promise<void> => {
      const args = on(id, file);
      const reader = await ask("files.saveOpen", args);
      // Read after saveOpen's answer, which a takeover's new core gives.
      const begun = generation;
      const writer = sink.getWriter();
      try {
        for (;;) {
          if (begun !== generation) throw takenOver();
          const chunk = await ask("files.readerNext", { reader });
          if (!(chunk instanceof Uint8Array)) break;
          await writer.write(chunk);
        }
        await writer.close();
      } catch (thrown) {
        // A reader of an old core is gone, and the new core knows its
        // handle as nothing: the save ended with the takeover.
        const error = begun !== generation ? takenOver() : thrown;
        await ask("files.readerClose", { reader }).catch(() => {});
        await writer.abort(error).catch(() => {});
        throw error;
      }
    },
    subscribe: (
      file: NcStoredFile,
      listener: (state: NcFileState) => void,
    ): Stop => {
      if (closed()) return () => {};
      const args = on(id, file);
      const key = `${id}/${file.id}`;
      let followed = followers.get(key);
      if (followed === undefined) {
        followed = { space: id, file, listeners: listenersOf<NcFileState>() };
        followers.set(key, followed);
        ask("files.subscribe", args).catch(() => {});
      }
      followed.listeners.add(listener);
      const held = followed;
      return () => {
        held.listeners.delete(listener);
        if (held.listeners.size() === 0 && followers.get(key) === held) {
          followers.delete(key);
          if (!closed()) ask("files.unsubscribe", args).catch(() => {});
        }
      };
    },
  });

  const db: DbFiles = {
    localSize: async (): Promise<number> =>
      Number(await ask("files.localSize", {})),
    subscribe: (listener: (event: NcFileEvent) => void): Stop => {
      if (closed()) return () => {};
      loadListeners.add(listener);
      if (!following) {
        following = true;
        ask("files.follow", {}).catch(() => {});
      }
      return () => {
        loadListeners.delete(listener);
      };
    },
  };

  /** Whether `message` was a file event, which it then hands out. */
  const heard = (message: { event?: string }): boolean => {
    const event = message as Record<string, unknown>;
    if (message.event === "fileLater") {
      const n = Number(event.later ?? 0);
      const waiter = waiting.get(n);
      waiting.delete(n);
      if (waiter === undefined) early.set(n, event as Later);
      else settle(waiter, event as Later);
      return true;
    }
    if (message.event === "fileState") {
      const state = stateOf(event.state).state;
      const followed = followers.get(`${event.space}/${event.file}`);
      // Only a state that differs: after a takeover the new core answers
      // the subscribe with the state it has, mostly the one a listener
      // heard last.
      followed?.listeners.deliver(state);
      return true;
    }
    if (message.event === "fileLoaded") {
      const file = storedFileOf(event.file);
      if (file === undefined) return true;
      const loaded: NcFileEvent = {
        space: String(event.space),
        file,
        state: stateOf(event.state).state,
      };
      for (const listener of loadListeners) listener(loaded);
      return true;
    }
    return false;
  };

  /** Another tab took the database over: its core follows nothing yet, knows none of the old core's handles, and numbers its later calls anew, so no result of the old core may settle a call. A keep that waits is asked again, once the page is visible; a save or an addition begun before ends with the old core (a Blob's addition begins again, once the page is visible). */
  const reopened = () => {
    generation += 1;
    const pending = [...waiting.values()];
    waiting.clear();
    early.clear();
    for (const waiter of pending) {
      if (waiter.call === "files.keep") deferred.push(waiter);
      else waiter.reject(takenOver());
    }
    askAgainWhenVisible();
    for (const { space, file } of followers.values()) {
      ask("files.subscribe", on(space, file)).catch(() => {});
    }
    if (following) ask("files.follow", {}).catch(() => {});
  };

  /** Asks the deferred keeps again, now if the page is visible, else once it is. */
  const askAgainWhenVisible = () => {
    if ((deferred.length === 0 && restarts.length === 0) || listening) return;
    if (!hidden()) {
      for (const waiter of deferred.splice(0)) {
        ask(waiter.call, waiter.args).then(waiter.resolve, waiter.reject);
      }
      for (const restart of restarts.splice(0)) restart();
      return;
    }
    listening = true;
    const page = (globalThis as { document?: VisiblePage }).document;
    const shown = () => {
      if (hidden()) return;
      page?.removeEventListener("visibilitychange", shown);
      listening = false;
      if (!closed()) askAgainWhenVisible();
    };
    page?.addEventListener("visibilitychange", shown);
  };
  let listening = false;

  const clear = () => {
    for (const waiter of deferred.splice(0)) {
      waiter.reject(new NcError("closed", texts.DATABASE_CLOSED));
    }
    // Each begins again and fails, as the database is closed.
    for (const restart of restarts.splice(0)) restart();
    followers.clear();
    loadListeners.clear();
    for (const waiter of waiting.values()) {
      waiter.reject(new NcError("closed", texts.DATABASE_CLOSED));
    }
    waiting.clear();
    early.clear();
  };

  return { space, db, heard, reopened, clear };
};
