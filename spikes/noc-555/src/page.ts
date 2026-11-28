// The spike's page: Anna's editor on the real binding (packages/sdk, bind)
// and the real ncEditor (packages/tiptap), over a fake core. The app holds
// the editor the way option b asks: it reads it from onEditor.
import type { Editor } from "@tiptap/core";
import StarterKit from "@tiptap/starter-kit";
import * as Y from "yjs";
import { bind } from "../../../packages/sdk/src/richText/binding.ts";
import { ncEditor } from "spike:ncEditor";
import { editorVocabulary } from "../../../packages/tiptap/src/vocabulary.ts";
import { ANNA, fakeCore, seed } from "./core.ts";

const kit = [StarterKit.configure({ undoRedo: false })];
const vocabulary = editorVocabulary(kit);

type Log = { at: number; what: string; [k: string]: unknown };

const setup = (kb: number) => {
  document.body.innerHTML = '<div id="editor"></div>';
  const element = document.getElementById("editor") as HTMLElement;
  const log: Log[] = [];
  const initial = seed(kb);
  const { core, port, writes, benWritesCallout } = fakeCore(initial);
  const tracedPort = {
    ...port,
    pull: (sv: Uint8Array) => {
      note("pull");
      return port.pull(sv);
    },
  };
  const body = bind(
    { client: ANNA, state: Y.encodeStateAsUpdate(core), writable: true },
    tracedPort,
    (e) => log.push({ at: performance.now(), what: "refused", e: String(e) }),
    { vocabulary, known: () => vocabulary },
  );
  const editors: Editor[] = [];
  // What the app holds: the editor onEditor handed it last.
  let held: Editor | undefined;
  const note = (what: string, extra: Record<string, unknown> = {}) =>
    log.push({ at: performance.now(), what, ...extra });
  // onDestroy is called without arguments.
  const appSees = (what: string) => (props?: { editor: Editor }) =>
    note(what, {
      heldDestroyed: held ? held.isDestroyed : null,
      argIsHeld: props ? props.editor === held : null,
      argIndex: props ? editors.indexOf(props.editor) : null,
    });
  const composing = body.composing;
  body.composing = (open: boolean) => {
    note(`body.composing(${open})`);
    composing(open);
  };
  const mounted = ncEditor(body, {
    element,
    extensions: kit,
    editorOptions: {
      onCreate: appSees("onCreate"),
      onTransaction: appSees("onTransaction"),
      onSelectionUpdate: appSees("onSelectionUpdate"),
      onFocus: appSees("onFocus"),
      onDestroy: appSees("onDestroy") as never,
      onUpdate: appSees("onUpdate"),
    },
    onEditor: (editor) => {
      editors.push(editor);
      held = editor;
      editor.on("contentError", () => note("contentError"));
      note("onEditor", {
        index: editors.length - 1,
        editable: editor.isEditable,
        focused: element.contains(document.activeElement),
        selection: editor.state.selection.from,
      });
      if (editors.length > 1) {
        requestAnimationFrame(() =>
          setTimeout(() => note("frameAfterRebuild")),
        );
      }
    },
  });
  for (const type of ["compositionstart", "compositionend", "blur", "focus"]) {
    element.addEventListener(
      type,
      (e) =>
        note(type, {
          data: (e as CompositionEvent).data,
        }),
      true,
    );
  }
  const text = (doc: Y.Doc) => doc.getXmlFragment("default").toString();
  return {
    body,
    core,
    writes,
    log,
    editors,
    element,
    mounted,
    get held() {
      return held as Editor;
    },
    /** Ben's write reaches Anna: the core folds it and tells the binding. */
    ben: () => {
      benWritesCallout();
      note("benArrives");
      // Not awaited: during a composition the pull waits for its end.
      void body.folded();
      return true;
    },
    annaText: () => text(body.doc),
    coreText: () => text(core),
    plain: () => held?.getText() ?? "",
  };
};

let current: ReturnType<typeof setup> | undefined;

/** A synthetic IME for browsers without one in Playwright: the events a browser fires, with the DOM change the IME makes. */
const ime = {
  node: undefined as Text | undefined,
  offset: 0,
  len: 0,
  start() {
    const sel = document.getSelection() as Selection;
    const target = sel.anchorNode as Node;
    if (target.nodeType !== Node.TEXT_NODE) throw new Error("caret not in text");
    this.node = target as Text;
    this.offset = sel.anchorOffset;
    this.len = 0;
    const el = (target.parentElement as HTMLElement) ?? document.body;
    el.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true, data: "" }));
  },
  update(data: string) {
    const node = this.node as Text;
    const el = node.parentElement as HTMLElement;
    el.dispatchEvent(new CompositionEvent("compositionupdate", { bubbles: true, data }));
    node.replaceData(this.offset, this.len, data);
    this.len = data.length;
    document.getSelection()?.collapse(node, this.offset + data.length);
    el.dispatchEvent(
      new InputEvent("input", { bubbles: true, data, inputType: "insertCompositionText", isComposing: true }),
    );
  },
  end(data: string) {
    const node = this.node as Text;
    const el = (node.parentElement as HTMLElement) ?? document.body;
    el.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true, data }));
    el.dispatchEvent(
      new InputEvent("input", { bubbles: true, data, inputType: "insertCompositionText", isComposing: false }),
    );
  },
};

declare global {
  interface Window {
    spike: unknown;
  }
}

window.spike = {
  setup: (kb: number) => {
    current?.mounted.destroy();
    current = setup(kb);
    return true;
  },
  get s() {
    return current;
  },
  ime,
  Y,
};
