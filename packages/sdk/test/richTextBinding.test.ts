// The rich-text editor binding's Y.Doc (RFC 0013, "An editor: the
// binding"; NOC-461, 4b): it writes the editor's edits as one change at
// each pause in typing, holds a write while an IME composition is open
// (Carsten, 2026-11-22, NOC-467), applies what the core folded under an
// origin of its own, which it never writes back, and keeps one
// UndoManager that takes back only this binding's own edits. A fake core
// stands in for the bridge: it applies each write to a Yjs document of its
// own and answers a pull from it.
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import * as Y from "yjs";
import {
  bind,
  MAX_HOLD_MS,
  PAUSE_MS,
  type RichTextPort,
} from "../src/richText/binding.ts";

const CLIENT = 1001;

/** The core's document, the writes it took, and a port onto it. */
const fakeCore = (refuse = false) => {
  const core = new Y.Doc();
  const writes: Uint8Array[] = [];
  const port: RichTextPort = {
    pull: async (stateVector) => Y.encodeStateAsUpdate(core, stateVector),
    write: async (update) => {
      if (refuse) throw new Error("refused");
      writes.push(update);
      Y.applyUpdate(core, update);
    },
    close: async () => {},
  };
  return { core, writes, port };
};

const opened = (core: Y.Doc, writable = true) => ({
  client: CLIENT,
  state: Y.encodeStateAsUpdate(core),
  writable,
});

const text = (doc: Y.Doc) => doc.getXmlFragment("default").toString();

/** Types `words` into a paragraph at the end, as an editor would. */
const type = (doc: Y.Doc, words: string) => {
  const root = doc.getXmlFragment("default");
  doc.transact(() => root.insert(root.length, [new Y.XmlText(words)]));
};

/** Lets the binding's promises settle. */
const settle = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

describe("the doc", () => {
  test("is made under the leased client id and loaded from the core's state", () => {
    const { core, port } = fakeCore();
    type(core, "Before");
    const body = bind(opened(core), port);
    expect(body.doc.clientID).toBe(CLIENT);
    expect(text(body.doc)).toBe("Before");
  });
});

describe("the write at each pause", () => {
  test("waits for 500 ms without an edit, then writes one change", async () => {
    const { core, writes, port } = fakeCore();
    const body = bind(opened(core), port);
    type(body.doc, "H");
    type(body.doc, "i");
    await vi.advanceTimersByTimeAsync(PAUSE_MS - 1);
    expect(writes).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(1);
    await settle();
    expect(writes).toHaveLength(1);
    expect(text(core)).toBe(text(body.doc));
  });

  test("writes after at most 2 s of typing without a pause", async () => {
    const { core, writes, port } = fakeCore();
    const body = bind(opened(core), port);
    for (let t = 0; t < MAX_HOLD_MS; t += 100) {
      type(body.doc, "x");
      await vi.advanceTimersByTimeAsync(100);
    }
    await settle();
    expect(writes).toHaveLength(1);
  });

  test("writes at once when the page is hidden", async () => {
    const { core, writes, port } = fakeCore();
    const body = bind(opened(core), port);
    type(body.doc, "Bye");
    await body.hidden();
    expect(writes).toHaveLength(1);
    expect(text(core)).toBe(text(body.doc));
  });

  test("writes what is left when the binding closes, then closes the port", async () => {
    const { core, writes, port } = fakeCore();
    const close = vi.spyOn(port, "close");
    const body = bind(opened(core), port);
    type(body.doc, "Last words");
    await body.close();
    expect(writes).toHaveLength(1);
    expect(close).toHaveBeenCalledOnce();
  });

  test("writes nothing for a reader's binding", async () => {
    const { core, writes, port } = fakeCore();
    const body = bind(opened(core, false), port);
    expect(body.writable).toBe(false);
    type(body.doc, "Not mine to write");
    await vi.advanceTimersByTimeAsync(MAX_HOLD_MS * 2);
    await body.close();
    expect(writes).toHaveLength(0);
  });
});

describe("what other members write", () => {
  test("is pulled from the core and never written back", async () => {
    const { core, writes, port } = fakeCore();
    const body = bind(opened(core), port);
    const other = new Y.Doc();
    Y.applyUpdate(other, Y.encodeStateAsUpdate(core));
    type(other, "From Bob");
    Y.applyUpdate(core, Y.encodeStateAsUpdate(other));
    await body.folded();
    expect(text(body.doc)).toBe(text(core));
    await vi.advanceTimersByTimeAsync(MAX_HOLD_MS * 2);
    await settle();
    expect(writes).toHaveLength(0);
  });

  test("a write holds only this binding's own client id", async () => {
    const { core, writes, port } = fakeCore();
    const body = bind(opened(core), port);
    const other = new Y.Doc();
    type(other, "Theirs");
    Y.applyUpdate(core, Y.encodeStateAsUpdate(other));
    await body.folded();
    type(body.doc, "Mine");
    await vi.advanceTimersByTimeAsync(PAUSE_MS);
    await settle();
    expect(writes).toHaveLength(1);
    const clients = [
      ...Y.decodeStateVector(
        Y.encodeStateVectorFromUpdate(Y.mergeUpdates(writes)),
      ).keys(),
    ];
    expect(clients).toEqual([CLIENT]);
  });
});

describe("an IME composition", () => {
  test("holds the write until compositionend", async () => {
    const { core, writes, port } = fakeCore();
    const body = bind(opened(core), port);
    body.composing(true);
    type(body.doc, "か");
    await vi.advanceTimersByTimeAsync(PAUSE_MS * 2);
    await settle();
    expect(writes).toHaveLength(0);
    body.composing(false);
    await settle();
    expect(writes).toHaveLength(1);
  });

  test("holds it for at most 2 s", async () => {
    const { core, writes, port } = fakeCore();
    const body = bind(opened(core), port);
    body.composing(true);
    type(body.doc, "か");
    await vi.advanceTimersByTimeAsync(MAX_HOLD_MS - 1);
    expect(writes).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(1);
    await settle();
    expect(writes).toHaveLength(1);
  });
});

describe("the UndoManager", () => {
  test("takes back this binding's edit, and the undo is written too", async () => {
    const { core, writes, port } = fakeCore();
    const body = bind(opened(core), port);
    type(body.doc, "Oops");
    await vi.advanceTimersByTimeAsync(PAUSE_MS);
    await settle();
    body.undoManager.undo();
    expect(text(body.doc)).toBe("");
    await vi.advanceTimersByTimeAsync(PAUSE_MS);
    await settle();
    expect(writes).toHaveLength(2);
    expect(text(core)).toBe("");
  });

  test("never takes back what another member wrote", async () => {
    const { core, port } = fakeCore();
    const body = bind(opened(core), port);
    const other = new Y.Doc();
    type(other, "Bob's");
    Y.applyUpdate(core, Y.encodeStateAsUpdate(other));
    await body.folded();
    expect(body.undoManager.canUndo()).toBe(false);
    body.undoManager.undo();
    expect(text(body.doc)).toBe(text(core));
  });
});

describe("the status (NOC-538, Q2)", () => {
  test("is shown while every write goes through", async () => {
    const { core, port } = fakeCore();
    const body = bind(opened(core), port);
    type(body.doc, "Fine");
    await body.hidden();
    expect(body.status).toEqual({ status: "shown" });
  });

  test("turns read-only when the core refuses a write, and tells onStatus once", async () => {
    const { core, writes, port } = fakeCore(true);
    const body = bind(opened(core), port);
    const heard: unknown[] = [];
    body.onStatus((status) => heard.push(status));
    type(body.doc, "Refused");
    await body.hidden();
    expect(body.status).toEqual({ status: "readOnly" });
    expect(heard).toEqual([{ status: "readOnly" }]);
    type(body.doc, "More");
    await body.hidden();
    expect(writes).toHaveLength(0);
    expect(heard).toHaveLength(1);
  });

  test("a listener that stops listening hears nothing more", async () => {
    const { core, port } = fakeCore(true);
    const body = bind(opened(core), port);
    const heard: unknown[] = [];
    const stop = body.onStatus((status) => heard.push(status));
    stop();
    type(body.doc, "Refused");
    await body.hidden();
    expect(heard).toEqual([]);
  });
});

test("a reader's binding is read-only from the start", () => {
  const { core, port } = fakeCore();
  const body = bind(opened(core, false), port);
  expect(body.status).toEqual({ status: "readOnly" });
});

describe("a pull while a composition is open (NOC-555)", () => {
  const otherWrites = (core: Y.Doc, words: string) => {
    const other = new Y.Doc();
    Y.applyUpdate(other, Y.encodeStateAsUpdate(core));
    type(other, words);
    Y.applyUpdate(core, Y.encodeStateAsUpdate(other));
  };

  test("waits for compositionend, so the editor never meets a new node mid-composition", async () => {
    const { core, port } = fakeCore();
    const body = bind(opened(core), port);
    body.composing(true);
    otherWrites(core, "From Bob");
    const pulled = body.folded();
    await settle();
    expect(text(body.doc)).toBe("");
    body.composing(false);
    await pulled;
    expect(text(body.doc)).toBe(text(core));
  });

  test("waits for at most 2 s", async () => {
    const { core, port } = fakeCore();
    const body = bind(opened(core), port);
    body.composing(true);
    otherWrites(core, "From Bob");
    const pulled = body.folded();
    await vi.advanceTimersByTimeAsync(MAX_HOLD_MS - 1);
    expect(text(body.doc)).toBe("");
    await vi.advanceTimersByTimeAsync(1);
    await pulled;
    expect(text(body.doc)).toBe(text(core));
  });

  // NOC-627: at the cap, a change with a node or mark the editor lacks
  // would end the composition (Carsten, 2026-11-28).
  const known = { nodes: ["paragraph"], marks: ["bold"] };
  const otherAdds = (core: Y.Doc, change: (root: Y.XmlFragment) => void) => {
    const other = new Y.Doc();
    Y.applyUpdate(other, Y.encodeStateAsUpdate(core));
    other.transact(() => change(other.getXmlFragment("default")));
    Y.applyUpdate(core, Y.encodeStateAsUpdate(other));
  };
  const paragraphOf = (words: string, marks?: Record<string, unknown>) => {
    const p = new Y.XmlElement("paragraph");
    const t = new Y.XmlText();
    t.insert(0, words, marks);
    p.insert(0, [t]);
    return p;
  };

  test("at the cap, a change the editor can show is applied", async () => {
    const { core, port } = fakeCore();
    const body = bind(opened(core), port, () => {}, { known: () => known });
    body.composing(true);
    otherAdds(core, (root) =>
      root.insert(0, [paragraphOf("Bold", { bold: true })]),
    );
    const pulled = body.folded();
    await vi.advanceTimersByTimeAsync(MAX_HOLD_MS);
    await pulled;
    expect(text(body.doc)).toBe(text(core));
  });

  test("at the cap, a change with a node the editor lacks waits for compositionend", async () => {
    const { core, port } = fakeCore();
    const body = bind(opened(core), port, () => {}, { known: () => known });
    body.composing(true);
    otherAdds(core, (root) => {
      const callout = new Y.XmlElement("callout");
      callout.insert(0, [paragraphOf("Careful.")]);
      root.insert(0, [callout]);
    });
    let done = false;
    const pulled = body.folded().then(() => {
      done = true;
    });
    await vi.advanceTimersByTimeAsync(MAX_HOLD_MS * 3);
    expect(text(body.doc)).toBe("");
    expect(done).toBe(false);
    body.composing(false);
    await pulled;
    expect(text(body.doc)).toBe(text(core));
  });

  test("at the cap, a change with a mark the editor lacks waits for compositionend, and so do later folds", async () => {
    const { core, port } = fakeCore();
    const body = bind(opened(core), port, () => {}, { known: () => known });
    body.composing(true);
    otherAdds(core, (root) =>
      root.insert(0, [paragraphOf("Lit", { highlight: { color: "red" } })]),
    );
    const first = body.folded();
    await vi.advanceTimersByTimeAsync(MAX_HOLD_MS);
    otherAdds(core, (root) => root.insert(1, [paragraphOf("Plain")]));
    const second = body.folded();
    await vi.advanceTimersByTimeAsync(MAX_HOLD_MS * 3);
    expect(text(body.doc)).toBe("");
    body.composing(false);
    await Promise.all([first, second]);
    expect(text(body.doc)).toBe(text(core));
  });

  test("a placeholder the editor declared counts as a name it knows", async () => {
    const { core, port } = fakeCore();
    const body = bind(opened(core), port, () => {}, { known: () => known });
    body.known({ nodes: ["callout"], marks: [] });
    body.composing(true);
    otherAdds(core, (root) => root.insert(0, [new Y.XmlElement("callout")]));
    const pulled = body.folded();
    await vi.advanceTimersByTimeAsync(MAX_HOLD_MS);
    await pulled;
    expect(text(body.doc)).toBe(text(core));
  });
});

test("a lease used before keeps its client id, though the state holds its items", async () => {
  const { core, writes, port } = fakeCore();
  const before = new Y.Doc();
  before.clientID = CLIENT;
  type(before, "Written last time");
  Y.applyUpdate(core, Y.encodeStateAsUpdate(before));
  const body = bind(opened(core), port);
  expect(body.doc.clientID).toBe(CLIENT);
  type(body.doc, " and now");
  await body.hidden();
  expect(writes).toHaveLength(1);
  // The write continues the client id's clocks, so it is read by its
  // range, not as a state vector from clock 0.
  const clients = [
    ...Y.parseUpdateMeta(writes[0] ?? new Uint8Array()).from.keys(),
  ];
  expect(clients).toEqual([CLIENT]);
});

// NOC-647: a pull that fails is not silent. The editor then does not show
// all the core holds, so the binding reports it as not fully shown, with
// the reason, and as shown again once a pull succeeds. It stays writable:
// what it writes merges with what it missed.
test("a pull that fails reports the document as not fully shown, and the next that succeeds as shown", async () => {
  const { core, port } = fakeCore();
  let fail = true;
  const failing: RichTextPort = {
    ...port,
    pull: async (stateVector) => {
      if (fail) throw new Error("the worker is gone");
      return port.pull(stateVector);
    },
  };
  const body = bind(opened(core), failing);
  await expect(body.folded()).rejects.toThrow("the worker is gone");
  expect(body.status).toEqual({
    status: "notFullyShown",
    reason: "the latest changes could not be loaded: the worker is gone",
  });
  expect(body.writable).toBe(true);
  fail = false;
  type(core, "Hello");
  await body.folded();
  expect(body.status).toEqual({ status: "shown" });
  expect(text(body.doc)).toBe("Hello");
});
