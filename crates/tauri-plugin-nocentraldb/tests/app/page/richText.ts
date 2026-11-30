// The test app's rich-text phase (NOC-681; RFC 0020, "Rich text"): a
// paragraph typed into a rich-text binding just before the page reloads is
// there once the page opens the database again. On WebKit, on macOS and
// Linux, nothing the page sends on its way out reaches the plugin; the
// binding's outbox keeps what it had not written yet in localStorage, and
// the next open writes it (RFC 0013, "When the page goes away: the
// outbox"). The page runs twice, before and after the reload, and tells the
// two apart by what it left in sessionStorage.

import { nc } from "@nocentraldb/sdk";
import { tauri } from "@nocentraldb/sdk/tauri";
import * as Y from "yjs";
import base from "../../../../nocentraldb/tests/model/model.lock.json";

/** The test model's lock with a rich-text body on tasks, as the browser's reload test builds it. */
const lock = (() => {
  const copy = structuredClone(base) as {
    collections: { tasks: { fields: Record<string, unknown> } };
  };
  copy.collections.tasks.fields.body = {
    rule: 1,
    since: 3,
    type: "ncdb/richText",
    vocabulary: { marks: [], nodes: ["paragraph"] },
  };
  return copy;
})();

const model = nc.model({
  tasks: nc.collection({
    title: nc.string(),
    body: nc.richText({ vocabulary: { nodes: ["paragraph"], marks: [] } }),
  }),
});

const NAME = "e2e-rich";
const KEY = "ncdb-e2e-rich";
/** The time between the last keystroke and the reload, within the ticket's 100 ms. */
const WITHIN_MS = 50;
const BOTH = ["Written long before", "Typed just before"];

const open = () => nc.open({ model, lock, name: NAME, core: tauri() });

/** Appends a paragraph of `text` to the binding's document, as an editor would. */
const append = (doc: Y.Doc, text: string) => {
  const paragraph = new Y.XmlElement("paragraph");
  paragraph.insert(0, [new Y.XmlText(text)]);
  const root = doc.getXmlFragment("default");
  root.insert(root.length, [paragraph]);
};

type Check = (step: string, ok: boolean, detail?: string) => Promise<void>;

/** Before the reload: types two paragraphs, the last one 50 ms before the page reloads. */
const typeAndReload = async () => {
  const db = await open();
  const space = await db.spaces.create();
  const { ids } = await space.create(model.tasks, { title: "Note" });
  const note = ids[0] as string;
  const editor = await space.richText(model.tasks, note, "body");
  append(editor.doc, BOTH[0] as string);
  await editor.hidden();
  sessionStorage.setItem(KEY, JSON.stringify({ space: space.id, note }));
  append(editor.doc, BOTH[1] as string);
  await new Promise((resolve) => setTimeout(resolve, WITHIN_MS));
  location.reload();
};

/** After the reload: the body holds both paragraphs. */
const readBack = async (
  check: Check,
  { space, note }: { space: string; note: string },
) => {
  sessionStorage.removeItem(KEY);
  const db = await open();
  const opened = await db.spaces.get(space);
  const body = (await opened.get(model.tasks, note))?.body;
  await check(
    "a rich-text paragraph typed 50 ms before a reload is there after it",
    body === BOTH.join("\n\n"),
    JSON.stringify(body),
  );
  await db.close();
};

/** The phase: types and reloads, or, after the reload, reads back; answers whether it is done. */
export const richText = async (check: Check): Promise<boolean> => {
  const typed = sessionStorage.getItem(KEY);
  if (typed === null) {
    await typeAndReload();
    return false;
  }
  await readBack(check, JSON.parse(typed));
  return true;
};
