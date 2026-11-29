// What a binding has not had answered, for the outbox in the page (RFC
// 0013, "When the page goes away: the outbox"; NOC-655): the edits that
// wait for the pause and the write in flight, merged into one update, and
// a call once the core has answered all of them, accepted or refused.
import { expect, test } from "vitest";
import * as Y from "yjs";
import { bind, type RichTextPort } from "../src/richText/binding.ts";

const CLIENT = 1001;

const type = (doc: Y.Doc, words: string) => {
  const root = doc.getXmlFragment("default");
  doc.transact(() => root.insert(root.length, [new Y.XmlText(words)]));
};

/** A port whose writes wait until `answer` is called; `refuse` makes them fail. */
const slowPort = () => {
  const core = new Y.Doc();
  let pending: (() => void)[] = [];
  let refuse = false;
  const port: RichTextPort = {
    pull: async (stateVector) => Y.encodeStateAsUpdate(core, stateVector),
    write: (update) =>
      new Promise<void>((resolve, reject) => {
        pending.push(() => {
          if (refuse) return reject(new Error("refused"));
          Y.applyUpdate(core, update);
          resolve();
        });
      }),
    close: async () => {},
  };
  return {
    core,
    port,
    refuse: () => {
      refuse = true;
    },
    answer: async () => {
      // The binding sends its write a microtask after it was asked to.
      await new Promise((resolve) => setTimeout(resolve, 0));
      const now = pending;
      pending = [];
      for (const go of now) go();
      await new Promise((resolve) => setTimeout(resolve, 0));
    },
  };
};

const opened = (core: Y.Doc) => ({
  client: CLIENT,
  state: Y.encodeStateAsUpdate(core),
  writable: true,
});

/** What `update` shows on top of `base`, or in a fresh document. */
const shown = (update: Uint8Array | undefined, base?: Y.Doc) => {
  const doc = new Y.Doc();
  if (base) Y.applyUpdate(doc, Y.encodeStateAsUpdate(base));
  if (update) Y.applyUpdate(doc, update);
  return doc.getXmlFragment("default").toString();
};

test("the edits that wait and the write in flight are unanswered until the core answers", async () => {
  const fake = slowPort();
  const body = bind(opened(fake.core), fake.port);
  let answered = 0;
  body.onAnswered(() => {
    answered += 1;
  });
  expect(body.unanswered()).toBeUndefined();
  type(body.doc, "Sent");
  const sent = body.hidden();
  type(body.doc, " and waiting");
  expect(shown(body.unanswered())).toBe("Sent and waiting");
  await fake.answer();
  await sent;
  expect(shown(body.unanswered(), fake.core)).toBe("Sent and waiting");
  expect(shown(undefined, fake.core)).toBe("Sent");
  expect(answered).toBe(0);
  const rest = body.hidden();
  await fake.answer();
  await rest;
  expect(body.unanswered()).toBeUndefined();
  expect(answered).toBe(1);
});

test("a refused write is answered too", async () => {
  const fake = slowPort();
  const body = bind(opened(fake.core), fake.port);
  let answered = 0;
  body.onAnswered(() => {
    answered += 1;
  });
  type(body.doc, "Refused");
  fake.refuse();
  const sent = body.hidden();
  await fake.answer();
  await sent;
  expect(body.unanswered()).toBeUndefined();
  expect(answered).toBe(1);
});
