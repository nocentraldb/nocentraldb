// The page of the two-editor tests (NOC-647), which
// ncEditorTwoEditors.e2e.test.mjs bundles with esbuild: two real bindings
// (packages/sdk, bind), each with a real ncEditor (packages/tiptap), from
// their source, over one fake core, as two browsers on one device edit
// one note. What one binding writes, the core folds, and it tells the other
// binding to pull, as the SDK does after a fold of the object.
import { ncEditor } from "@nocentraldb/tiptap";
import StarterKit from "@tiptap/starter-kit";
import * as Y from "yjs";
import { bind } from "../../../packages/sdk/src/richText/binding.ts";
import { editorVocabulary } from "../../../packages/tiptap/src/vocabulary.ts";

const kit = [StarterKit.configure({ undoRedo: false })];
const vocabulary = editorVocabulary(kit);

const paragraph = (words) => {
  const p = new Y.XmlElement("paragraph");
  p.insert(0, [new Y.XmlText(words)]);
  return p;
};

/** The paragraphs of a Y.Doc's document, as text. */
const paragraphsOf = (doc) =>
  doc
    .getXmlFragment("default")
    .toArray()
    .map((block) => block.toArray().map(String).join(""));

const setUp = () => {
  document.body.innerHTML = '<div id="a"></div><div id="b"></div>';
  const core = new Y.Doc();
  core
    .getXmlFragment("default")
    .insert(0, [paragraph("Probieren wir das mal")]);
  const sides = {};
  const open = (name, client) => {
    const element = document.getElementById(name);
    const port = {
      pull: async (vector) => Y.encodeStateAsUpdate(core, vector),
      write: async (update) => {
        Y.applyUpdate(core, update);
        // The other side's SDK sees the fold and pulls.
        for (const [other, side] of Object.entries(sides)) {
          if (other !== name) void side.body.folded();
        }
      },
      close: async () => {},
    };
    const body = bind(
      { client, state: Y.encodeStateAsUpdate(core), writable: true },
      port,
      () => {},
      { vocabulary, known: () => vocabulary },
    );
    const editors = [];
    const mounted = ncEditor(body, {
      element,
      extensions: kit,
      onEditor: (editor) => editors.push(editor),
    });
    sides[name] = { body, editors, mounted, element };
  };
  open("a", 1001);
  open("b", 2002);
  return {
    sides,
    /** The core's paragraphs: what a read of the store shows. */
    core: () => paragraphsOf(core),
    /** The paragraphs of a side's binding document. */
    doc: (name) => paragraphsOf(sides[name].body.doc),
    /** The paragraphs a side's open editor shows. */
    shown: (name) => {
      const editor = sides[name].editors.at(-1);
      const out = [];
      editor.state.doc.forEach((node) => {
        out.push(node.textContent);
      });
      return out;
    },
    /** Puts the caret at the end of a side's last paragraph, with the focus. */
    caretAtEnd: (name) => {
      const editor = sides[name].editors.at(-1);
      editor.commands.focus("end");
    },
  };
};

window.twoEditors = { setUp, ready: true };
