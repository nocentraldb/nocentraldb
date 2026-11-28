// A fake core for the spike: it holds the field's document as the core's
// fold would, answers the binding's pulls, records every write, and lets
// Ben, a member on a newer app version, write a node Anna's schema lacks.
import * as Y from "yjs";

export const ANNA = 1001;
export const BEN = 2002;
const SEED = 3003;

export interface Write {
  at: number;
  /** The client ids whose items the write adds. */
  clients: number[];
  bytes: number;
}

/** A document of about `kb` kilobytes of text, in paragraphs of about 100 characters. */
export const seed = (kb: number): Y.Doc => {
  const doc = new Y.Doc();
  doc.clientID = SEED;
  const root = doc.getXmlFragment("default");
  const line =
    "Anna writes a careful line of text that a paragraph holds, word by word, ";
  const paragraphs: Y.XmlElement[] = [];
  let size = 0;
  for (let i = 0; size < kb * 1024; i++) {
    const p = new Y.XmlElement("paragraph");
    const text = `${i}: ${line}${"x".repeat(20)}`;
    p.insert(0, [new Y.XmlText(text)]);
    paragraphs.push(p);
    size += text.length;
  }
  root.insert(0, paragraphs);
  return doc;
};

export const fakeCore = (initial: Y.Doc) => {
  const core = new Y.Doc();
  core.clientID = 9;
  Y.applyUpdate(core, Y.encodeStateAsUpdate(initial));
  const writes: Write[] = [];
  const port = {
    pull: async (sv: Uint8Array) => Y.encodeStateAsUpdate(core, sv),
    write: async (update: Uint8Array) => {
      const { structs } = Y.decodeUpdate(update);
      writes.push({
        at: performance.now(),
        clients: [...new Set(structs.map((s) => s.id.client))],
        bytes: update.length,
      });
      Y.applyUpdate(core, update);
    },
    close: async () => {},
  };
  /** Ben appends a callout, which Anna's schema lacks, and the core folds it. */
  const benWritesCallout = (text = "Ben's note") => {
    const ben = new Y.Doc();
    ben.clientID = BEN;
    Y.applyUpdate(ben, Y.encodeStateAsUpdate(core));
    const before = Y.encodeStateVector(core);
    const root = ben.getXmlFragment("default");
    const callout = new Y.XmlElement("callout");
    callout.setAttribute("tone", "warn");
    const p = new Y.XmlElement("paragraph");
    p.insert(0, [new Y.XmlText(text)]);
    callout.insert(0, [p]);
    root.insert(root.length, [callout]);
    Y.applyUpdate(core, Y.encodeStateAsUpdate(ben, before));
  };
  return { core, port, writes, benWritesCallout };
};
