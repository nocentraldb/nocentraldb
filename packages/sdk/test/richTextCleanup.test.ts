// The binding writes back Yjs's formatting cleanup (Carsten, 2026-11-28,
// NOC-617 A; NOC-621). When a pull deletes a whole formatted run, Yjs
// deletes the empty pair of marks left behind, in the binding's Y.Doc only.
// The core, like Yrs, keeps them, so a later insert placed exactly between
// them would read bold in the core and plain in the editor. The binding
// writes those deletions back, so every copy converges on the same
// formatting, and nothing else of a pull. The fake core here keeps marks as
// Yrs does: it holds the updates it took, merged, and never integrates them
// into a Y.Doc that could clean up.
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import * as Y from "yjs";
import {
  bind,
  MAX_HOLD_MS,
  type RichTextPort,
} from "../src/richText/binding.ts";

/** A core that keeps every mark: the updates it took, and a port onto them. */
const yrsLikeCore = (first: Uint8Array) => {
  const updates = [first];
  const writes: Uint8Array[] = [];
  const state = () => Y.mergeUpdates(updates);
  const port = (): RichTextPort => ({
    pull: async (stateVector) => Y.diffUpdate(state(), stateVector),
    write: async (update) => {
      writes.push(update);
      updates.push(update);
    },
    close: async () => {},
  });
  return { updates, writes, state, port };
};

type Run = { insert: string; attributes?: Record<string, unknown> };

/** The paragraph's runs of text, neighbours with the same formatting joined. */
const runs = (doc: Y.Doc) => {
  const joined: Run[] = [];
  for (const run of paragraph(doc).toDelta() as Run[]) {
    const last = joined[joined.length - 1];
    if (
      last &&
      JSON.stringify(last.attributes) === JSON.stringify(run.attributes)
    ) {
      last.insert += run.insert;
    } else {
      joined.push({ ...run });
    }
  }
  return joined;
};

/** The paragraph as a document loaded fresh from `state` reads it. */
const read = (state: Uint8Array) => {
  const doc = new Y.Doc();
  Y.applyUpdate(doc, state);
  return runs(doc);
};

const paragraph = (doc: Y.Doc) =>
  doc.getXmlFragment("default").get(0) as Y.XmlText;

/** Walks the paragraph's items, deleted ones and marks included. */
const items = (doc: Y.Doc) => {
  const found: Y.Item[] = [];
  let item = paragraph(doc)._start;
  while (item) {
    found.push(item);
    item = item.right;
  }
  return found;
};

/** "a bold b" with "bold" bold, written by a writer of its own. */
const writer = () => {
  const doc = new Y.Doc();
  doc.clientID = 1;
  const text = new Y.XmlText();
  doc.getXmlFragment("default").insert(0, [text]);
  text.insert(0, "a ");
  text.insert(2, "bold", { bold: true });
  text.insert(6, " b", {});
  return doc;
};

/** The writer's update since `before`. */
const since = (doc: Y.Doc, before: Uint8Array) =>
  Y.encodeStateAsUpdate(doc, before);

/** Deletes the run `run` and nothing else, as Yrs does: its marks stay. */
const deleteRunOnly = (doc: Y.Doc, run: string) => {
  const before = Y.encodeStateVector(doc);
  doc.transact((tr) => {
    for (const item of items(doc)) {
      if ((item.content as Y.ContentString).str === run) item.delete(tr);
    }
  });
  return since(doc, before);
};

/** Places `words` exactly between the two marks around the deleted run, as an honest writer may. */
const insertBetweenMarks = (doc: Y.Doc, words: string) => {
  const before = Y.encodeStateVector(doc);
  const marks = items(doc).filter(
    (item) => item.content instanceof Y.ContentFormat,
  );
  const [start, end] = [marks[0], marks[marks.length - 1]];
  if (!start || !end) throw new Error("the paragraph holds no marks");
  doc.transact((tr) => {
    const item = new Y.Item(
      Y.createID(doc.clientID, Y.getState(doc.store, doc.clientID)),
      start,
      start.lastId,
      end,
      end.id,
      paragraph(doc),
      null,
      new Y.ContentString(words),
    );
    item.integrate(tr, 0);
  });
  return since(doc, before);
};

const opened = (client: number, state: Uint8Array) => ({
  client,
  state,
  writable: true,
});

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

test("after an insert between the marks, editor and core read the same text and formatting", async () => {
  const agent = writer();
  const core = yrsLikeCore(Y.encodeStateAsUpdate(agent));
  const body = bind(opened(1001, core.state()), core.port());
  core.updates.push(deleteRunOnly(agent, "bold"));
  await body.folded();
  await vi.advanceTimersByTimeAsync(MAX_HOLD_MS);
  // The agent, which holds both marks, places text between them.
  core.updates.push(insertBetweenMarks(agent, "Z"));
  await body.folded();
  expect(runs(body.doc)).toEqual(read(core.state()));
  expect(read(core.state())).toEqual([{ insert: "a Z b" }]);
});

test("two open editors writing the same deletion converge", async () => {
  const agent = writer();
  const core = yrsLikeCore(Y.encodeStateAsUpdate(agent));
  const one = bind(opened(1001, core.state()), core.port());
  const two = bind(opened(1002, core.state()), core.port());
  core.updates.push(deleteRunOnly(agent, "bold"));
  await one.folded();
  await two.folded();
  await vi.advanceTimersByTimeAsync(MAX_HOLD_MS);
  expect(core.writes).toHaveLength(2);
  core.updates.push(insertBetweenMarks(agent, "Z"));
  await one.folded();
  await two.folded();
  await vi.advanceTimersByTimeAsync(MAX_HOLD_MS);
  const reads = [runs(one.doc), runs(two.doc)];
  expect(reads).toEqual([read(core.state()), read(core.state())]);
  expect(Y.encodeStateVector(one.doc)).toEqual(Y.encodeStateVector(two.doc));
  expect(read(core.state())).toEqual([{ insert: "a Z b" }]);
});

test("a pull that triggers no cleanup writes nothing", async () => {
  const agent = writer();
  const core = yrsLikeCore(Y.encodeStateAsUpdate(agent));
  const body = bind(opened(1001, core.state()), core.port());
  // Part of the run goes, so its marks still hold text, and plain text comes.
  const before = Y.encodeStateVector(agent);
  paragraph(agent).delete(2, 2);
  paragraph(agent).insert(0, "x", {});
  core.updates.push(since(agent, before));
  await body.folded();
  await vi.advanceTimersByTimeAsync(MAX_HOLD_MS);
  expect(core.writes).toHaveLength(0);
  expect(runs(body.doc)).toEqual(read(core.state()));
});

test("the binding's undo takes back the person's edit, not the cleanup", async () => {
  const agent = writer();
  const core = yrsLikeCore(Y.encodeStateAsUpdate(agent));
  const body = bind(opened(1001, core.state()), core.port());
  paragraph(body.doc).insert(8, "!", {});
  await vi.advanceTimersByTimeAsync(MAX_HOLD_MS);
  core.updates.push(deleteRunOnly(agent, "bold"));
  await body.folded();
  await vi.advanceTimersByTimeAsync(MAX_HOLD_MS);
  body.undoManager.undo();
  await vi.advanceTimersByTimeAsync(MAX_HOLD_MS);
  const marks = items(body.doc).filter(
    (item) => item.content instanceof Y.ContentFormat && !item.deleted,
  );
  expect(marks.map((item) => (item.content as Y.ContentFormat).value)).toEqual([
    null,
  ]);
  expect(runs(body.doc)).toEqual(read(core.state()));
  expect(read(core.state())).toEqual([{ insert: "a  b" }]);
});
