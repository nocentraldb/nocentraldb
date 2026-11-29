// The page of ncEditor's rebuild tests (NOC-626) and of its render tests
// (NOC-557), which ncEditorRebuild.e2e.test.mjs and renderWrites.e2e.test.mjs
// bundle with esbuild: the real binding
// (packages/sdk, bind) and the real ncEditor (packages/tiptap), both from
// their source, over a fake core, as the spike on NOC-555 ran them. Anna's
// editor has StarterKit; Ben, on a newer app, writes a callout it lacks,
// which the core folds and Anna's binding pulls. The render tests open it on
// other paragraphs, with Link's autolink on, and count the binding's writes.
import { ncEditor } from "@nocentraldb/tiptap";
import StarterKit from "@tiptap/starter-kit";
import * as Y from "yjs";
import { bind } from "../../../packages/sdk/src/richText/binding.ts";
import { editorVocabulary } from "../../../packages/tiptap/src/vocabulary.ts";

const ANNA = 1001;
const BEN = 2002;
const kit = [StarterKit.configure({ undoRedo: false })];
const linkKit = [
  StarterKit.configure({ undoRedo: false, link: { autolink: true } }),
];
const vocabulary = editorVocabulary(kit);

const paragraph = (words) => {
  const p = new Y.XmlElement("paragraph");
  p.insert(0, [new Y.XmlText(words)]);
  return p;
};

/** A core that folds what it is given and answers the binding's pulls. */
const fakeCore = (paragraphs) => {
  const core = new Y.Doc();
  core.getXmlFragment("default").insert(0, paragraphs.map(paragraph));
  const writes = [];
  const port = {
    pull: async (vector) => Y.encodeStateAsUpdate(core, vector),
    write: async (update) => {
      writes.push(update);
      Y.applyUpdate(core, update);
    },
    close: async () => {},
  };
  /** Ben appends `nodes`, and the core folds them. */
  const benAppends = (nodes) => {
    const ben = new Y.Doc();
    ben.clientID = BEN;
    Y.applyUpdate(ben, Y.encodeStateAsUpdate(core));
    const before = Y.encodeStateVector(core);
    const root = ben.getXmlFragment("default");
    root.insert(root.length, nodes);
    Y.applyUpdate(core, Y.encodeStateAsUpdate(ben, before));
  };
  /** Ben appends a callout, which Anna's schema lacks. */
  const benWritesCallout = () => {
    const callout = new Y.XmlElement("callout");
    callout.insert(0, [paragraph("Ben's note")]);
    benAppends([callout]);
  };
  return { core, port, writes, benAppends, benWritesCallout };
};

/** Anna's editor on `paragraphs`; `autolink` adds Link's autolink, configured explicitly. */
const setUp = ({ paragraphs = ["Hello"], autolink = false } = {}) => {
  document.body.innerHTML = '<div id="editor"></div>';
  const element = document.getElementById("editor");
  const { core, port, writes, benAppends, benWritesCallout } =
    fakeCore(paragraphs);
  const body = bind(
    { client: ANNA, state: Y.encodeStateAsUpdate(core), writable: true },
    port,
    () => {},
    { vocabulary, known: () => vocabulary },
  );
  const editors = [];
  const mounted = ncEditor(body, {
    element,
    extensions: autolink ? linkKit : kit,
    onEditor: (editor) => editors.push(editor),
  });
  /** Puts the caret at the end of the first paragraph, with the focus. */
  const caretAtEnd = () => {
    const p = element.querySelector(".ProseMirror > p");
    p.closest(".ProseMirror").focus();
    document.getSelection().collapse(p.lastChild, p.lastChild.length);
  };
  return {
    body,
    core,
    writes,
    editors,
    mounted,
    caretAtEnd,
    /** Ben's write reaches Anna: the core folds it and tells the binding, whose pull waits while a composition is open. */
    ben: () => {
      benWritesCallout();
      void body.folded();
    },
    /** Ben appends paragraphs of `words`, which Anna's editor shows, and the binding pulls them. */
    benParagraphs: (words) => {
      benAppends(words.map(paragraph));
      void body.folded();
    },
    /** The text of Anna's first paragraph, in her Y.Doc. */
    first: () => body.doc.getXmlFragment("default").get(0).get(0).toString(),
  };
};

/** A synthetic IME: the events a browser fires, with the DOM change an IME makes. */
const ime = {
  start() {
    const selection = document.getSelection();
    this.node = selection.anchorNode;
    this.offset = selection.anchorOffset;
    this.length = 0;
    this.node.parentElement.dispatchEvent(
      new CompositionEvent("compositionstart", { bubbles: true, data: "" }),
    );
  },
  update(data) {
    const element = this.node.parentElement;
    element.dispatchEvent(
      new CompositionEvent("compositionupdate", { bubbles: true, data }),
    );
    this.node.replaceData(this.offset, this.length, data);
    this.length = data.length;
    document.getSelection().collapse(this.node, this.offset + data.length);
    element.dispatchEvent(
      new InputEvent("input", {
        bubbles: true,
        data,
        inputType: "insertCompositionText",
        isComposing: true,
      }),
    );
  },
  end(data) {
    const element = this.node.parentElement ?? document.body;
    element.dispatchEvent(
      new CompositionEvent("compositionend", { bubbles: true, data }),
    );
    element.dispatchEvent(
      new InputEvent("input", {
        bubbles: true,
        data,
        inputType: "insertCompositionText",
        isComposing: false,
      }),
    );
  },
};

window.rebuild = { setUp, ime, ready: true };
