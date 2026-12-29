// NcFile (RFC 0022, "How rich text shows a file"; RFC 0013; NOC-853, part
// 3): an inline node named `ncFile` that names an object and its file
// field, `space`, `id` and `field`, with `alt`, and holds no file
// reference and no key. The editor shows what the app's `render` gives for
// the target, the alt text until then and when it gives nothing. Pasting
// or dropping files calls the app's `place` for each, which creates the
// file's object and answers the target; the editor inserts an embed for
// it, or nothing when `place` answers nothing.
import { Editor } from "@tiptap/core";
import Collaboration from "@tiptap/extension-collaboration";
import { Slice } from "@tiptap/pm/model";
import StarterKit from "@tiptap/starter-kit";
import { afterEach, expect, test } from "vitest";
import * as Y from "yjs";
import { NcFile, type NcFileOptions, type NcFileTarget } from "../src/index.ts";

const SPACE = "0123456789abcdef0123456789abcdef";
const IMAGE = "fedcba9876543210fedcba9876543210";
const TARGET: NcFileTarget = { space: SPACE, id: IMAGE, field: "original" };
const editors: Editor[] = [];
afterEach(() => {
  for (const editor of editors.splice(0)) editor.destroy();
});
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

/** An editor on a fresh Y.Doc with `options`. */
const editorWith = (options: Partial<NcFileOptions>) => {
  const doc = new Y.Doc();
  const element = document.createElement("div");
  document.body.append(element);
  const editor = new Editor({
    element,
    extensions: [
      StarterKit.configure({ undoRedo: false }),
      NcFile.configure(options),
      Collaboration.configure({ document: doc }),
    ],
  });
  editors.push(editor);
  const shown = () =>
    element.querySelector('[data-type="ncFile"]') as HTMLElement | null;
  return { doc, editor, shown };
};

const embed = (alt = "Whiteboard") => ({
  type: "ncFile",
  attrs: { ...TARGET, alt },
});

test("stores the object, its field and the alt text, and nothing of the file", () => {
  const { doc, editor } = editorWith({});
  editor.commands.insertContent([{ type: "text", text: "Plan: " }, embed()]);
  // The Yjs element the core reads, by its name; toString() lowercases it.
  const paragraph = doc.getXmlFragment("default").get(0) as Y.XmlElement;
  const stored = paragraph.get(1) as Y.XmlElement;
  expect(stored.nodeName).toBe("ncFile");
  expect(stored.getAttributes()).toEqual({ ...TARGET, alt: "Whiteboard" });
  expect(stored.length).toBe(0);
  expect(editor.getJSON().content?.[0]?.content?.[1]).toEqual(embed());
});

test("shows what render gives, the alt text until then", async () => {
  let resolve: (node: Node) => void = () => {};
  const seen: NcFileTarget[] = [];
  const { editor, shown } = editorWith({
    render: (target) => {
      seen.push(target);
      return new Promise<Node>((done) => {
        resolve = done;
      });
    },
  });
  editor.commands.insertContent(embed());
  expect(seen).toEqual([TARGET]);
  expect(shown()?.textContent).toBe("Whiteboard");
  const image = document.createElement("img");
  image.setAttribute("src", "blob:preview");
  resolve(image);
  await tick();
  expect(shown()?.querySelector("img")?.getAttribute("src")).toBe(
    "blob:preview",
  );
});

test("shows the alt text when render gives nothing or fails", async () => {
  const { editor, shown } = editorWith({
    render: () => {
      throw new Error("no such object");
    },
  });
  editor.commands.insertContent(embed("A scan"));
  expect(shown()?.textContent).toBe("A scan");
});

/** The editor's paste handler, as a paste of `files` calls it. */
const paste = (editor: Editor, files: File[]) =>
  editor.view.someProp("handlePaste", (handle) =>
    handle(
      editor.view,
      {
        clipboardData: { files, getData: () => "", types: [] },
        preventDefault: () => {},
      } as unknown as ClipboardEvent,
      Slice.empty,
    ),
  );

test("a pasted file goes to place, and its answer is embedded with the file's name", async () => {
  const placed: File[] = [];
  const { editor } = editorWith({
    place: async (file) => {
      placed.push(file);
      return TARGET;
    },
  });
  const file = new File([new Uint8Array(3)], "whiteboard.jpg", {
    type: "image/jpeg",
  });
  expect(paste(editor, [file])).toBe(true);
  await tick();
  expect(placed).toEqual([file]);
  expect(editor.getJSON().content?.[0]?.content).toEqual([
    embed("whiteboard.jpg"),
  ]);
});

test("a file place answers nothing for is not embedded, and a paste without files is the editor's", async () => {
  const { editor } = editorWith({ place: async () => undefined });
  const file = new File([new Uint8Array(3)], "notes.pdf");
  expect(paste(editor, [file])).toBe(true);
  await tick();
  expect(JSON.stringify(editor.getJSON())).not.toContain("ncFile");
  expect(paste(editor, [])).toBeFalsy();
});
