// The React example of option b: the app holds the editor in state and
// takes each one ncEditor hands to onEditor. It records every render, and
// a shortcut handler registered once, which keeps the first editor in its
// closure, as an app easily writes it.
import type { Editor } from "@tiptap/core";
import StarterKit from "@tiptap/starter-kit";
import { StrictMode, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import * as Y from "yjs";
import { bind } from "../../../packages/sdk/src/richText/binding.ts";
import { ncEditor } from "../../../packages/tiptap/src/ncEditor.ts";
import { editorVocabulary } from "../../../packages/tiptap/src/vocabulary.ts";
import { ANNA, fakeCore, seed } from "./core.ts";

const kit = [StarterKit.configure({ undoRedo: false })];
const vocabulary = editorVocabulary(kit);

const renders: { at: number; index: number; destroyed: boolean | null }[] = [];
const editors: Editor[] = [];
const stale: { at: number; result: string }[] = [];
let mounts = 0;

const { core, port, benWritesCallout } = fakeCore(seed(1));
const body = bind(
  { client: ANNA, state: Y.encodeStateAsUpdate(core), writable: true },
  port,
  () => {},
  { vocabulary, known: () => vocabulary },
);

const Toolbar = ({ editor }: { editor: Editor | null }) => (
  <button
    type="button"
    id="bold"
    onMouseDown={(e) => {
      e.preventDefault();
      editor?.chain().focus().toggleBold().run();
    }}
  >
    Bold {editor ? (editor.isActive("bold") ? "on" : "off") : "-"}
  </button>
);

const App = () => {
  const [editor, setEditor] = useState<Editor | null>(null);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    mounts += 1;
    const m = ncEditor(body, {
      element: ref.current as HTMLDivElement,
      extensions: kit,
      onEditor: (e) => {
        editors.push(e);
        setEditor(e);
      },
    });
    return () => m.destroy();
  }, []);
  // A handler registered once, with the editor of the first render that has one.
  useEffect(() => {
    if (!editor) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "F2") return;
      try {
        const ok = editor.commands.insertContent("[F2]");
        stale.push({ at: performance.now(), result: `returned ${ok}` });
      } catch (error) {
        stale.push({ at: performance.now(), result: `threw ${error}` });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // biome-ignore lint/correctness/useExhaustiveDependencies: deliberately stale, as an app easily writes it
  }, [editor === null]);
  renders.push({
    at: performance.now(),
    index: editor ? editors.indexOf(editor) : -1,
    destroyed: editor ? editor.isDestroyed : null,
  });
  return (
    <>
      <Toolbar editor={editor} />
      <div id="editor" ref={ref} />
    </>
  );
};

document.body.innerHTML = '<div id="root"></div>';
createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <App />
  </StrictMode>,
);

declare global {
  interface Window {
    spike: unknown;
  }
}
window.spike = {
  renders,
  editors,
  stale,
  get mounts() {
    return mounts;
  },
  ben: () => {
    benWritesCallout();
    void body.folded();
    return true;
  },
  annaText: () => body.doc.getXmlFragment("default").toString(),
  coreText: () => core.getXmlFragment("default").toString(),
  flush: () => body.hidden(),
};
