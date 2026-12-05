// An update from another Y.Doc applied to the binding's document (NOC-728;
// Carsten, 2026-12-01, option 1): its items stand under a client id the
// binding did not lease and the core did not deliver, so no member could
// fold them. The binding fails loudly: it writes the edits of its own that
// came before, reloads the document from the core, and reports
// `{ status: "notSaved", code: "richTextForeignUpdate" }` until its next
// write is accepted.
import { expect, test } from "vitest";
import * as Y from "yjs";
import { bind, type RichTextPort } from "../src/richText/binding.ts";

const CLIENT = 1001;

const typeInto = (doc: Y.Doc, words: string) => {
  const root = doc.getXmlFragment("default");
  doc.transact(() => root.insert(root.length, [new Y.XmlText(words)]));
};

const corePort = () => {
  const core = new Y.Doc();
  const writes: Uint8Array[] = [];
  const port: RichTextPort = {
    pull: async (stateVector) => Y.encodeStateAsUpdate(core, stateVector),
    write: async (update) => {
      writes.push(update);
      Y.applyUpdate(core, update);
    },
    close: async () => {},
  };
  return { core, port, writes };
};

const text = (doc: Y.Doc) => doc.getXmlFragment("default").toString();

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

/** The client ids whose items `update` adds. */
const clientsOf = (update: Uint8Array) =>
  new Set(Y.decodeUpdate(update).structs.map((s) => s.id.client));

test("an update from another Y.Doc is not shown as if stored: the binding reloads and reports it", async () => {
  const { core, port, writes } = corePort();
  const body = bind(
    { client: CLIENT, state: Y.encodeStateAsUpdate(core), writable: true },
    port,
  );
  const reloads: Y.Doc[] = [];
  body.onReload((doc) => reloads.push(doc));
  typeInto(body.doc, "Mine. ");
  const other = new Y.Doc();
  Y.applyUpdate(other, Y.encodeStateAsUpdate(body.doc));
  typeInto(other, "Foreign.");
  Y.applyUpdate(
    body.doc,
    Y.encodeStateAsUpdate(other, Y.encodeStateVector(body.doc)),
  );
  await body.hidden();
  await settle();
  // What the binding typed itself is written; the foreign items never are.
  expect(text(core)).toBe("Mine. ");
  for (const update of writes) expect([...clientsOf(update)]).toEqual([CLIENT]);
  // The document shows only what the core holds, and the app is told.
  expect(reloads).toHaveLength(1);
  expect(text(body.doc)).toBe("Mine. ");
  expect(body.status).toEqual({
    status: "notSaved",
    code: "richTextForeignUpdate",
  });
  // The binding stays writable; its next accepted write clears the status.
  typeInto(body.doc, "More.");
  await body.hidden();
  expect(text(core)).toBe("Mine. More.");
  expect(body.status).toEqual({ status: "shown" });
});

test("what the core delivers and what the binding writes under a renewed lease are its own", async () => {
  const { core, port } = corePort();
  const body = bind(
    { client: CLIENT, state: Y.encodeStateAsUpdate(core), writable: true },
    port,
  );
  // Another member's text arrives through the core.
  const member = new Y.Doc();
  typeInto(member, "Theirs. ");
  Y.applyUpdate(core, Y.encodeStateAsUpdate(member));
  await body.folded();
  typeInto(body.doc, "Mine. ");
  body.leased(2002);
  typeInto(body.doc, "Again.");
  await body.hidden();
  expect(body.status).toEqual({ status: "shown" });
  expect(text(core)).toBe("Theirs. Mine. Again.");
});
