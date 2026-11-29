// The rich-text editor binding's Y.Doc (RFC 0013, "An editor: the
// binding"; NOC-461): a Yjs document under the client id the core leased,
// loaded from the field's state, which the binding keeps in step with the
// core. Internal: the public call that opens it comes with the owner's
// answers on NOC-538.
//
// - The editor's edits are written as one change at each pause in typing:
//   after PAUSE_MS without an edit, after at most MAX_HOLD_MS of typing,
//   and when the page is hidden or the binding closes (Carsten,
//   2026-11-21, NOC-430).
// - While an IME composition is open, the write waits for its end, and for
//   at most MAX_HOLD_MS since the first edit not yet written (Carsten,
//   2026-11-22, NOC-467).
// - What the core folded is applied under the binding's own origin, which
//   the binding never writes back and its UndoManager never takes back.
//   The one exception is Yjs's formatting cleanup: when a pull leaves an
//   empty pair of marks, Yjs deletes it in a transaction of its own,
//   without an origin, while the pull is applied. The binding writes those
//   deletions back, so every copy converges on the same formatting, and
//   its UndoManager does not take them back (Carsten, 2026-11-28, NOC-617
//   A).
//   While an IME composition is open, it is applied at its end, and after
//   at most MAX_HOLD_MS: TipTap ends a composition itself when it meets a
//   node its schema lacks, before any rebuild can wait for compositionend
//   (NOC-555; Carsten, 2026-11-27, NOC-556). At MAX_HOLD_MS, a pulled
//   change that adds a node or mark the editor lacks, which would end the
//   composition, waits for its end instead, with every pull after it;
//   without the editor's names (`known`), the binding cannot tell and
//   applies it (Carsten, 2026-11-28, NOC-627).
// - One UndoManager for the document, which every editor of the binding
//   uses (Carsten, 2026-11-22, NOC-467).
// - A pull that fails reports the document as not fully shown, with the
//   reason, until a pull succeeds; the binding stays writable, since what
//   it writes merges with what it missed (NOC-647).
// - The document outlives its lease: when another worker takes the
//   database over, the SDK opens the lease again (richText/space.ts), and
//   `leased` moves the document to the client id the new lease holds, if
//   it differs; items written before keep theirs (NOC-647).
import * as Y from "yjs";
import type { RichTextBinding, RichTextStatus, Vocabulary } from "../editor.ts";
import type { KnownNames } from "../known.ts";
import type { ReadOnlyReason } from "../readonly.ts";
import {
  type Known,
  undeclared,
  unknownAdded,
  unknownDeleted,
} from "./guard.ts";

export type { RichTextBinding, RichTextStatus, Vocabulary } from "../editor.ts";
export type { Known } from "./guard.ts";

/** The pause in typing after which the binding writes (RFC 0013, "An editor: the binding"). */
export const PAUSE_MS = 500;
/** The longest an edit waits to be written: while typing goes on, or while an IME composition is open. */
export const MAX_HOLD_MS = 2000;

/** The root fragment TipTap's collaboration binds (RFC 0013). */
const ROOT = "default";

/** What the binding asks of the core, through the bridge. */
export interface RichTextPort {
  /** The part of the field's document a document with this state vector lacks. */
  pull(stateVector: Uint8Array): Promise<Uint8Array>;
  /** Writes one Yjs update as a change; throws when the core refuses it. */
  write(update: Uint8Array): Promise<void>;
  /** Gives the leased client id back. */
  close(): Promise<void>;
}

/** What the core answered when the binding opened. */
export interface Opened {
  readonly client: number;
  readonly state: Uint8Array;
  readonly writable: boolean;
  /** Why the binding is read-only when it is not a reader's: `richTextOtherAccount`, a member of another account than the space's creating account, until a dependency update (RFC 0013, "A member of another account"). */
  readonly readOnly?: ReadOnlyReason;
}

/** The binding as the SDK holds it: the public one, and what the SDK itself calls. */
export interface Binding extends RichTextBinding {
  /** Pulls what the core folded since; call it after a fold of the field's object. While a composition is open, the pull waits for its end, for at most 2 s when the editor can show what it adds. */
  folded(): Promise<void>;
  /** Writes at once: the page is hidden. */
  hidden(): Promise<void>;
  /** The binding's lease was opened again, under a new worker (NOC-647): the document writes on under the client id the new lease holds. */
  leased(client: number): void;
  /** Every edit the core has not answered, the write in flight and those that wait, as one update; undefined when there is none (NOC-655). */
  unanswered(): Uint8Array | undefined;
  /** Calls `listener` each time the core has answered every write, accepted or refused, and nothing waits (NOC-655). */
  onAnswered(listener: () => void): () => void;
}

/** The code, and the read-only reason, of the rule for authors of another account (RFC 0013, "A member of another account"). */
const OTHER_ACCOUNT = "richTextOtherAccount";

/** Whether the core refused a write for the rule for authors of another account. */
const otherAccount = (error: unknown): boolean =>
  typeof error === "object" &&
  error !== null &&
  (error as { code?: unknown }).code === OTHER_ACCOUNT;

/** The origin under which the binding applies what the core folded. */
const FROM_CORE = Symbol("nocentraldb: from the core");

/** What the binding is opened with besides the core's answer. */
export interface BindOptions {
  /** The names the editor knows, which the guard checks deletions against; without it, the guard is off. */
  readonly known?: () => Known;
  /** The field's vocabulary from the lock; a document with other names is reported as not fully shown. */
  readonly vocabulary?: Vocabulary;
}

/** Opens the binding's document on what the core answered. `refused` hears of a write the core refused; the binding then writes nothing more, its status is `readOnly`, and it loads its document again from the core (`onReload`). */
export const bind = (
  opened: Opened,
  port: RichTextPort,
  refused: (error: unknown) => void = () => {},
  options: BindOptions = {},
): Binding => {
  let doc: Y.Doc;
  let undoManager: Y.UndoManager;
  // Unknown names a local edit not yet written deleted (the guard).
  let deletes: string[] = [];
  let trips = 0;
  // A pull is being applied: a transaction meanwhile is Yjs's formatting cleanup.
  let applying = false;
  const reloadListeners = new Set<(doc: Y.Doc) => void>();

  let declared: KnownNames = { nodes: [], marks: [] };
  /** What the guard knows: the binding's names and what the editor declared. */
  const knownNow = (): Known => {
    const base = options.known?.() ?? { nodes: [], marks: [] };
    const attributes: Record<string, string[]> = {};
    for (const source of [base.attributes, declared.attributes]) {
      for (const [node, keys] of Object.entries(source ?? {})) {
        attributes[node] = [...(attributes[node] ?? []), ...keys];
      }
    }
    return {
      nodes: [...base.nodes, ...declared.nodes],
      marks: [...base.marks, ...declared.marks],
      attributes,
    };
  };

  /** A document under the leased client id, loaded from `state`. */
  const load = (state: Uint8Array) => {
    const next = new Y.Doc();
    const root = next.getXmlFragment(ROOT);
    // The state may hold items of the leased client id, written before
    // under the same lease. Applied under that id, Yjs would draw a new one
    // ("another client seems to be using it"), so the id is set after.
    Y.applyUpdate(next, state, FROM_CORE);
    next.clientID = opened.client;
    // It tracks the edits made without an origin; an editor adds its own
    // (TipTap's sync plugin key, with @nocentraldb/tiptap). It never tracks
    // FROM_CORE, so what another member wrote is never taken back.
    const origins = undoManager?.trackedOrigins ?? new Set([null]);
    undoManager = new Y.UndoManager(root, {
      trackedOrigins: new Set(origins),
      captureTransaction: () => !applying,
    });
    root.observeDeep((events, tr) => {
      if (next !== doc || tr.origin === FROM_CORE || !options.known) return;
      // The editor's own names, its placeholders, count as known too.
      const names = unknownDeleted(events, knownNow());
      deletes = [...new Set([...deletes, ...names])];
    });
    next.on("update", (update: Uint8Array, origin: unknown) => {
      if (next !== doc) return;
      edited(update, origin);
    });
    doc = next;
  };

  let unwritten: Uint8Array[] = [];
  // The writes sent and not answered yet, for the outbox (NOC-655).
  const inFlight = new Set<Uint8Array>();
  const answeredListeners = new Set<() => void>();
  const answeredAll = () => {
    if (inFlight.size > 0 || unwritten.length > 0) return;
    for (const listener of [...answeredListeners]) {
      try {
        listener();
      } catch {
        // A listener's error is the listener's.
      }
    }
  };
  let pause: ReturnType<typeof setTimeout> | undefined;
  let hold: ReturnType<typeof setTimeout> | undefined;
  let composing = false;
  let stopped = !opened.writable;
  // Writes go one at a time, in order.
  let writing: Promise<void> = Promise.resolve();
  /** The read-only status, with the reason when the rule for authors of another account gives one. */
  const readOnly = (reason = opened.readOnly): RichTextStatus =>
    reason === undefined
      ? { status: "readOnly" }
      : { status: "readOnly", reason };
  let status: RichTextStatus = opened.writable
    ? { status: "shown" }
    : readOnly();
  const listeners = new Set<(status: RichTextStatus) => void>();
  const report = (next: RichTextStatus) => {
    status = next;
    for (const listener of [...listeners]) {
      try {
        listener(next);
      } catch {
        // A listener that throws misses nothing the others hear.
      }
    }
  };

  // Pulls asked for while a composition is open, run as one at its end.
  let waiting: { resolve: () => void; reject: (e: unknown) => void }[] = [];
  let pullCap: ReturnType<typeof setTimeout> | undefined;
  /** Reports the document as not fully shown while it holds names the vocabulary does not declare. */
  const checkVocabulary = () => {
    if (!options.vocabulary || status.status !== "shown") return;
    const names = undeclared(doc.getXmlFragment(ROOT), options.vocabulary);
    if (names.length === 0) return;
    report({
      status: "notFullyShown",
      reason: `the content uses names this version of the app does not declare: ${names.join(", ")}`,
    });
  };

  // A pull at the cap held a node or mark the editor lacks: every pull waits for compositionend.
  let heldToEnd = false;
  const apply = (missing: Uint8Array) => {
    applying = true;
    try {
      Y.applyUpdate(doc, missing, FROM_CORE);
    } finally {
      applying = false;
    }
    checkVocabulary();
  };
  // The status a failed pull reported, which the next pull that succeeds clears.
  let pullFailed: RichTextStatus | undefined;
  /** What the core folded since, as a Yjs update; a pull that fails reports the document as not fully shown (NOC-647). */
  const fetchMissing = async () => {
    try {
      const missing = await port.pull(Y.encodeStateVector(doc));
      if (pullFailed !== undefined && status === pullFailed) {
        pullFailed = undefined;
        report({ status: "shown" });
      }
      return missing;
    } catch (error) {
      if (status.status === "shown") {
        pullFailed = {
          status: "notFullyShown",
          reason: `the latest changes could not be loaded: ${error instanceof Error ? error.message : String(error)}`,
        };
        report(pullFailed);
      }
      throw error;
    }
  };
  const pull = async () => {
    apply(await fetchMissing());
  };
  /** At the cap: applies the pull unless the composition is still open and it adds a name the editor lacks; then it holds it, and returns false. */
  const pullAtCap = async () => {
    const missing = await fetchMissing();
    if (
      composing &&
      options.known &&
      unknownAdded(missing, knownNow()).length > 0
    ) {
      heldToEnd = true;
      return false;
    }
    apply(missing);
    return true;
  };
  const pullWaiting = (atCap = false) => {
    clearTimeout(pullCap);
    pullCap = undefined;
    if (!atCap) heldToEnd = false;
    const now = waiting;
    waiting = [];
    if (now.length === 0) return;
    (atCap ? pullAtCap() : pull().then(() => true)).then(
      (applied) => {
        if (!applied) {
          // Held until compositionend, with the pulls asked for meanwhile.
          waiting = [...now, ...waiting];
          return;
        }
        for (const w of now) w.resolve();
      },
      (error) => {
        for (const w of now) w.reject(error);
      },
    );
  };

  const clearTimers = () => {
    clearTimeout(pause);
    clearTimeout(hold);
    pause = hold = undefined;
  };

  /** Loads the document again from the core's state and tells onReload. */
  const reload = async () => {
    load(await port.pull(Y.encodeStateVector(new Y.Doc())));
    for (const listener of [...reloadListeners]) {
      try {
        listener(doc);
      } catch {
        // A listener that throws misses nothing the others hear.
      }
    }
  };

  /** The guard refused the edits not yet written: reload once, then stop. */
  const refuse = async () => {
    const names = deletes;
    deletes = [];
    unwritten = [];
    answeredAll();
    trips += 1;
    if (trips > 1) {
      stopped = true;
      report({ status: "readOnly" });
      return;
    }
    await reload();
    report({
      status: "notFullyShown",
      reason: `the editor would delete parts it does not know: ${names.join(", ")}`,
    });
  };

  const write = (): Promise<void> => {
    clearTimers();
    if (!stopped && deletes.length > 0) {
      writing = writing.then(refuse);
      return writing;
    }
    if (stopped || unwritten.length === 0) return writing;
    const update = Y.mergeUpdates(unwritten);
    unwritten = [];
    inFlight.add(update);
    writing = writing.then(async () => {
      if (stopped) {
        inFlight.delete(update);
        answeredAll();
        return;
      }
      try {
        await port.write(update);
        inFlight.delete(update);
        answeredAll();
      } catch (error) {
        inFlight.delete(update);
        stopped = true;
        unwritten = [];
        report(readOnly(otherAccount(error) ? OTHER_ACCOUNT : opened.readOnly));
        refused(error);
        answeredAll();
        // The editor must not show text no change holds (RFC 0013, "A
        // reader"): the document is loaded again from the core.
        await reload();
      }
    });
    return writing;
  };

  function edited(update: Uint8Array, origin: unknown) {
    if (origin === FROM_CORE || stopped) return;
    unwritten.push(update);
    clearTimeout(pause);
    pause = setTimeout(() => {
      pause = undefined;
      if (!composing) void write();
    }, PAUSE_MS);
    hold ??= setTimeout(() => void write(), MAX_HOLD_MS);
  }

  load(opened.state);
  checkVocabulary();

  return {
    get doc() {
      return doc;
    },
    get undoManager() {
      return undoManager;
    },
    onReload: (listener) => {
      reloadListeners.add(listener);
      return () => reloadListeners.delete(listener);
    },
    writable: opened.writable,
    vocabulary: options.vocabulary ?? { nodes: [], marks: [] },
    get status() {
      return status;
    },
    onStatus: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    folded: () => {
      if (!composing) return pull();
      return new Promise<void>((resolve, reject) => {
        waiting.push({ resolve, reject });
        if (!heldToEnd) {
          pullCap ??= setTimeout(() => pullWaiting(true), MAX_HOLD_MS);
        }
      });
    },
    known: (names) => {
      declared = names;
    },
    composing: (open) => {
      composing = open;
      if (!open) pullWaiting();
      if (!open && unwritten.length > 0 && pause === undefined) void write();
    },
    hidden: () => write(),
    unanswered: () => {
      // What the guard would refuse is never kept: it is not written.
      const waiting = deletes.length > 0 || stopped ? [] : unwritten;
      const all = [...inFlight, ...waiting];
      return all.length === 0 ? undefined : Y.mergeUpdates(all);
    },
    onAnswered: (listener) => {
      answeredListeners.add(listener);
      return () => answeredListeners.delete(listener);
    },
    leased: (client) => {
      // Yjs writes new items under the new id; those written keep theirs.
      if (doc.clientID !== client) doc.clientID = client;
    },
    close: async () => {
      await write();
      stopped = true;
      undoManager.destroy();
      await port.close();
    },
  };
};
