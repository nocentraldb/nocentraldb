// A write the core refuses for storage (NOC-734; Carsten, 2026-12-01, A):
// on `storageFull` or `storageFailed`, the binding reports
// `{ status: "notSaved", code }`, keeps the edits it could not write, so
// nothing typed is lost, and writes them again on the next edit, on
// `retry()`, at a hide or at close. Once a write is accepted, the status
// goes back to what it was.
import { expect, test } from "vitest";
import * as Y from "yjs";
import { NcError } from "../src/error.ts";
import { bind, type RichTextPort } from "../src/richText/binding.ts";

const CLIENT = 1001;

const type = (doc: Y.Doc, words: string) => {
  const root = doc.getXmlFragment("default");
  doc.transact(() => root.insert(root.length, [new Y.XmlText(words)]));
};

/** A core whose writes fail with `failure` while it is set. */
const corePort = () => {
  const core = new Y.Doc();
  const state = { failure: undefined as string | undefined, writes: 0 };
  const port: RichTextPort = {
    pull: async (stateVector) => Y.encodeStateAsUpdate(core, stateVector),
    write: async (update) => {
      state.writes += 1;
      if (state.failure !== undefined) {
        throw new NcError(state.failure, "the write failed");
      }
      Y.applyUpdate(core, update);
    },
    close: async () => {},
  };
  return { core, port, state };
};

const opened = (core: Y.Doc) => ({
  client: CLIENT,
  state: Y.encodeStateAsUpdate(core),
  writable: true,
});

const text = (doc: Y.Doc) => doc.getXmlFragment("default").toString();

for (const code of ["storageFull", "storageFailed"]) {
  test(`a write refused with ${code} reports notSaved with the code and loses nothing typed`, async () => {
    const { core, port, state } = corePort();
    const refused: unknown[] = [];
    const body = bind(opened(core), port, (error) => refused.push(error));
    const seen: unknown[] = [];
    body.onStatus((status) => seen.push(status));
    state.failure = code;
    type(body.doc, "Hello");
    await body.hidden();
    expect(body.status).toEqual({ status: "notSaved", code });
    expect(seen).toEqual([{ status: "notSaved", code }]);
    // Not a refusal: the binding stays writable and keeps its document.
    expect(refused).toEqual([]);
    expect(text(body.doc)).toBe("Hello");
    expect(body.unanswered()).toBeDefined();
    // The space frees up; the next edit writes both.
    state.failure = undefined;
    type(body.doc, " world");
    await body.hidden();
    expect(text(core)).toBe("Hello world");
    expect(body.status).toEqual({ status: "shown" });
    expect(body.unanswered()).toBeUndefined();
  });
}

test("retry writes the kept edits again without a new edit", async () => {
  const { core, port, state } = corePort();
  const body = bind(opened(core), port);
  state.failure = "storageFull";
  type(body.doc, "Kept");
  await body.hidden();
  await body.retry();
  expect(body.status).toEqual({ status: "notSaved", code: "storageFull" });
  state.failure = undefined;
  await body.retry();
  expect(text(core)).toBe("Kept");
  expect(body.status).toEqual({ status: "shown" });
});

test("onAnswered waits until the kept edits are written", async () => {
  const { core, port, state } = corePort();
  const body = bind(opened(core), port);
  let answered = 0;
  body.onAnswered(() => {
    answered += 1;
  });
  state.failure = "storageFull";
  type(body.doc, "Kept");
  await body.hidden();
  // The outbox entry must stay: the core holds nothing of it.
  expect(answered).toBe(0);
  state.failure = undefined;
  await body.retry();
  expect(answered).toBe(1);
});

test("close with edits the core cannot store rejects with the code and keeps the binding open", async () => {
  const { core, port, state } = corePort();
  let closed = 0;
  const body = bind(opened(core), {
    ...port,
    close: async () => {
      closed += 1;
    },
  });
  state.failure = "storageFull";
  type(body.doc, "Kept");
  await expect(body.close()).rejects.toMatchObject({ code: "storageFull" });
  expect(closed).toBe(0);
  state.failure = undefined;
  await body.close();
  expect(text(core)).toBe("Kept");
  expect(closed).toBe(1);
});

test("a write refused for another reason still turns the binding read-only and reloads", async () => {
  const { core, port, state } = corePort();
  const body = bind(opened(core), port);
  state.failure = "notAllowed";
  type(body.doc, "Stray");
  await body.hidden();
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(body.status).toEqual({ status: "readOnly", reason: "notAllowed" });
  expect(text(body.doc)).toBe("");
});
