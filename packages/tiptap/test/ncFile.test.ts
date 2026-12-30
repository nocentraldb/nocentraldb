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

/** A `place` whose answers the test gives, in any order. */
const deferredPlace = () => {
  const asked: { file: File; answer: (target?: NcFileTarget) => void }[] = [];
  const place = (file: File) =>
    new Promise<NcFileTarget | undefined>((answer) => {
      asked.push({ file, answer });
    });
  return { asked, place };
};

/** A paste with `files` and the clipboard's `html`. */
const pasteWith = (editor: Editor, files: File[], html: string) =>
  editor.view.someProp("handlePaste", (handle) =>
    handle(
      editor.view,
      {
        clipboardData: {
          files,
          getData: (type: string) => (type === "text/html" ? html : ""),
          types: html === "" ? ["Files"] : ["text/html", "Files"],
        },
        preventDefault: () => {},
      } as unknown as ClipboardEvent,
      Slice.empty,
    ),
  );

/** A drop of `files` at document position `pos`, `moved` when it moves content of this editor. */
const drop = (editor: Editor, files: File[], pos: number, moved = false) => {
  editor.view.posAtCoords = () => ({ pos, inside: -1, affinity: 0 });
  return editor.view.someProp("handleDrop", (handle) =>
    handle(
      editor.view,
      {
        dataTransfer: { files, getData: () => "", types: ["Files"] },
        clientX: 0,
        clientY: 0,
        preventDefault: () => {},
      } as unknown as DragEvent,
      Slice.empty,
      moved,
    ),
  );
};

const photo = (name = "photo.jpg") =>
  new File([new Uint8Array(3)], name, { type: "image/jpeg" });
const target = (id: string): NcFileTarget => ({ ...TARGET, id });
const ID_B = "00000000000000000000000000000002";
const paragraphs = (editor: Editor) => editor.getJSON().content ?? [];

test("the embed goes where the file was pasted, though the person typed on before place answered", async () => {
  const { asked, place } = deferredPlace();
  const { editor } = editorWith({ place });
  editor.commands.insertContent("Before after");
  editor.commands.setTextSelection(8); // after "Before "
  pasteWith(editor, [photo()], "");
  editor.commands.insertContent("typed ");
  asked[0]?.answer(TARGET);
  await tick();
  expect(paragraphs(editor)[0]?.content).toEqual([
    { type: "text", text: "Before " },
    embed("photo.jpg"),
    { type: "text", text: "typed after" },
  ]);
  // The cursor stays after what the person typed.
  expect(editor.state.selection.from).toBe(8 + 1 + "typed ".length);
});

test("text the person selected after the paste is not replaced by the embed", async () => {
  const { asked, place } = deferredPlace();
  const { editor } = editorWith({ place });
  editor.commands.insertContent("Keep this text");
  editor.commands.setTextSelection(1);
  pasteWith(editor, [photo()], "");
  editor.commands.setTextSelection({ from: 6, to: 10 }); // "this"
  asked[0]?.answer(TARGET);
  await tick();
  expect(paragraphs(editor)[0]?.content).toEqual([
    embed("photo.jpg"),
    { type: "text", text: "Keep this text" },
  ]);
});

test("text selected at the paste is replaced, as a paste replaces it", async () => {
  const { asked, place } = deferredPlace();
  const { editor } = editorWith({ place });
  editor.commands.insertContent("Keep this text");
  editor.commands.setTextSelection({ from: 6, to: 10 }); // "this"
  pasteWith(editor, [photo()], "");
  asked[0]?.answer(TARGET);
  await tick();
  expect(paragraphs(editor)[0]?.content).toEqual([
    { type: "text", text: "Keep " },
    embed("photo.jpg"),
    { type: "text", text: " text" },
  ]);
});

test("several files keep their order, whichever place answers first", async () => {
  const { asked, place } = deferredPlace();
  const { editor } = editorWith({ place });
  editor.commands.insertContent("ab");
  editor.commands.setTextSelection(2);
  pasteWith(
    editor,
    [photo("one.jpg"), photo("two.jpg"), photo("three.jpg")],
    "",
  );
  asked[2]?.answer(target(ID_B));
  await tick();
  asked[0]?.answer(TARGET);
  await tick();
  asked[1]?.answer(undefined);
  await tick();
  expect(paragraphs(editor)[0]?.content).toEqual([
    { type: "text", text: "a" },
    embed("one.jpg"),
    { type: "ncFile", attrs: { ...target(ID_B), alt: "three.jpg" } },
    { type: "text", text: "b" },
  ]);
});

test("a paste whose HTML has text is the editor's, though it carries a picture of it", async () => {
  const placed: File[] = [];
  const { editor } = editorWith({
    place: async (file) => {
      placed.push(file);
      return TARGET;
    },
  });
  const html = "<table><tr><td>Revenue</td><td>12</td></tr></table>";
  expect(pasteWith(editor, [photo("image.png")], html)).toBeFalsy();
  expect(placed).toEqual([]);
});

test("a paste whose HTML is only an image goes to place", async () => {
  const placed: File[] = [];
  const { editor } = editorWith({
    place: async (file) => {
      placed.push(file);
      return TARGET;
    },
  });
  const html = '<meta charset="utf-8"><img src="https://example.com/a.png">';
  expect(pasteWith(editor, [photo("a.png")], html)).toBe(true);
  await tick();
  expect(placed.map((file) => file.name)).toEqual(["a.png"]);
});

test("a dropped file is embedded where it was dropped", async () => {
  const { editor } = editorWith({ place: async () => TARGET });
  editor.commands.insertContent("Drop here");
  editor.commands.setTextSelection(1);
  expect(drop(editor, [photo()], 6)).toBe(true); // after "Drop "
  await tick();
  expect(paragraphs(editor)[0]?.content).toEqual([
    { type: "text", text: "Drop " },
    embed("photo.jpg"),
    { type: "text", text: "here" },
  ]);
});

test("a drop outside text is embedded in the nearest text", async () => {
  const { editor } = editorWith({ place: async () => TARGET });
  editor.commands.insertContent("Text");
  expect(drop(editor, [photo()], 0)).toBe(true); // before the paragraph
  await tick();
  expect(paragraphs(editor)[0]?.content).toEqual([
    embed("photo.jpg"),
    { type: "text", text: "Text" },
  ]);
});

test("moving an embed inside the editor does not call place", async () => {
  const placed: File[] = [];
  const { editor } = editorWith({
    place: async (file) => {
      placed.push(file);
      return TARGET;
    },
  });
  editor.commands.insertContent([{ type: "text", text: "a" }, embed()]);
  expect(drop(editor, [photo()], 1, true)).toBeFalsy();
  expect(placed).toEqual([]);
});

test("nothing is embedded when the editor turned read-only before place answered", async () => {
  const { asked, place } = deferredPlace();
  const { editor } = editorWith({ place });
  pasteWith(editor, [photo()], "");
  editor.setEditable(false);
  asked[0]?.answer(TARGET);
  await tick();
  expect(JSON.stringify(editor.getJSON())).not.toContain("ncFile");
});

test("render answering null shows the alt text", () => {
  const { editor, shown } = editorWith({
    render: () => null as unknown as undefined,
  });
  editor.commands.insertContent(embed("A scan"));
  expect(shown()?.textContent).toBe("A scan");
});

test("the embed goes where the file was pasted, though another member wrote in the same paragraph meanwhile", async () => {
  const { asked, place } = deferredPlace();
  const mine = editorWith({ place });
  const theirs = editorWith({});
  mine.doc.on("update", (update: Uint8Array, origin: unknown) => {
    if (origin !== "remote") Y.applyUpdate(theirs.doc, update, "remote");
  });
  theirs.doc.on("update", (update: Uint8Array, origin: unknown) => {
    if (origin !== "remote") Y.applyUpdate(mine.doc, update, "remote");
  });
  mine.editor.commands.insertContent("Before after");
  mine.editor.commands.setTextSelection(8); // after "Before "
  pasteWith(mine.editor, [photo()], "");
  theirs.editor.commands.setTextSelection(1);
  theirs.editor.commands.insertContent("Note: ");
  asked[0]?.answer(TARGET);
  await tick();
  expect(paragraphs(mine.editor)[0]?.content).toEqual([
    { type: "text", text: "Note: Before " },
    embed("photo.jpg"),
    { type: "text", text: "after" },
  ]);
});

test("a place that throws at once embeds nothing for its file and still asks for the next", async () => {
  const asked: string[] = [];
  const { editor } = editorWith({
    place: (file) => {
      asked.push(file.name);
      if (file.name === "one.jpg") throw new Error("not async");
      return Promise.resolve(TARGET);
    },
  });
  expect(pasteWith(editor, [photo("one.jpg"), photo("two.jpg")], "")).toBe(
    true,
  );
  await tick();
  expect(asked).toEqual(["one.jpg", "two.jpg"]);
  expect(paragraphs(editor)[0]?.content).toEqual([embed("two.jpg")]);
});

test("files pasted in a code block go after it, in order, and the code stays whole", async () => {
  const { asked, place } = deferredPlace();
  const { editor } = editorWith({ place });
  editor.commands.setContent({
    type: "doc",
    content: [
      { type: "codeBlock", content: [{ type: "text", text: "let x = 1;" }] },
    ],
  });
  editor.commands.setTextSelection(5); // inside the code
  expect(pasteWith(editor, [photo("one.jpg"), photo("two.jpg")], "")).toBe(
    true,
  );
  asked[1]?.answer(target(ID_B));
  await tick();
  asked[0]?.answer(TARGET);
  await tick();
  // StarterKit's trailing node keeps an empty paragraph at the end.
  expect(paragraphs(editor).slice(0, 2)).toEqual([
    {
      type: "codeBlock",
      attrs: { language: null },
      content: [{ type: "text", text: "let x = 1;" }],
    },
    {
      type: "paragraph",
      content: [
        embed("one.jpg"),
        { type: "ncFile", attrs: { ...target(ID_B), alt: "two.jpg" } },
      ],
    },
  ]);
});
