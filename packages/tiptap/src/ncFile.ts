// NcFile (RFC 0022, "How rich text shows a file"; RFC 0013; NOC-853, part
// 3): an inline node named `ncFile` that names an object and its file
// field, `space`, `id` and `field`, with `alt`, the text for a reader who
// cannot see the file. It holds no file reference and no key, so the key
// never reaches the document, its Markdown or its history. In Markdown it
// reads `![alt](ncdb:<space id>/<object id>/<field>)`, for an image and for
// any other file alike.
//
// The editor shows what the app's `render` gives for the target, such as
// an inline preview from another field of the object at once and the
// original once it is local, or a link for a file that is no image; until
// then, and when `render` gives nothing or fails, it shows the alt text.
// Pasting or dropping files calls the app's `place` for each, which
// creates the file's object where the app chooses and answers the target;
// the editor embeds it with the file's name as its alt text, or nothing
// when `place` answers nothing. A paste whose HTML has text is the
// editor's, and moving content of the editor never calls `place`.
import { mergeAttributes, Node } from "@tiptap/core";
import type { Node as ProseMirrorNode } from "@tiptap/pm/model";
import {
  Plugin,
  PluginKey,
  Selection,
  type Transaction,
} from "@tiptap/pm/state";
import type { EditorView } from "@tiptap/pm/view";
import {
  absolutePositionToRelativePosition,
  relativePositionToAbsolutePosition,
  ySyncPluginKey,
} from "@tiptap/y-tiptap";
import type * as Y from "yjs";

/** What an embed names: the object's space id and object id, and its file field. */
export interface NcFileTarget {
  readonly space: string;
  readonly id: string;
  readonly field: string;
}

export interface NcFileOptions {
  /** What the editor shows for the target; nothing shows the alt text. */
  render: (
    target: NcFileTarget,
  ) => globalThis.Node | undefined | Promise<globalThis.Node | undefined>;
  /**
   * Creates the object of a pasted or dropped file and answers its target;
   * nothing embeds nothing. When it fails the editor embeds nothing and the
   * app tells the person. An editor closed or rebuilt before the answer
   * embeds nothing either, and the object it created stays without an embed.
   */
  place: (file: File) => Promise<NcFileTarget | undefined>;
}

/** An attribute kept as `data-<name>` in the HTML. */
const attribute = (name: string) => ({
  default: name === "alt" ? "" : null,
  parseHTML: (element: HTMLElement) => element.getAttribute(`data-${name}`),
  renderHTML: (attributes: Record<string, unknown>) => ({
    [`data-${name}`]: attributes[name],
  }),
});

/** Where a pasted or dropped file's embed goes until `place` answers. */
interface Waiting {
  readonly batch: number;
  readonly index: number;
  readonly pos: number;
}

/** What a transaction tells the plugin: files that wait, or one that is settled. */
type Meta =
  | { readonly wait: readonly Waiting[] }
  | {
      readonly settled: { batch: number; index: number };
      /** Where its embed went, in the transaction's document. */
      readonly at?: number;
    };

const key = new PluginKey<readonly Waiting[]>("ncFile");

/**
 * Maps each waiting file's place through `tr`. A person's typing at a
 * waiting place goes after it, so the embed lands where the file was
 * pasted; an embed inserted there keeps the later files of its paste after
 * it, so a paste's files keep their order whichever answers first.
 */
const mapped = (
  waiting: readonly Waiting[],
  tr: Transaction,
  remote: (waiting: Waiting) => number | null,
): readonly Waiting[] => {
  const meta = tr.getMeta(key) as Meta | undefined;
  if (meta !== undefined && "wait" in meta) return [...waiting, ...meta.wait];
  if (meta === undefined) {
    if (!tr.docChanged) return waiting;
    // Another member's change rebuilds the blocks it touched, so a place
    // in them is found again from where it stood in the Y.Doc.
    const isRemote = tr.getMeta(ySyncPluginKey)?.isChangeOrigin === true;
    return waiting.map((w) => ({
      ...w,
      pos: (isRemote ? remote(w) : null) ?? tr.mapping.map(w.pos, -1),
    }));
  }
  const { batch, index } = meta.settled;
  const from = waiting.find((w) => w.batch === batch && w.index === index)?.pos;
  const rest = waiting.filter((w) => w.batch !== batch || w.index !== index);
  const at = meta.at;
  if (at === undefined) return rest;
  // The files of the same paste that waited at the same place go round
  // the embed, the earlier ones before it and the later ones after it;
  // every other place maps through the transaction, which may have added
  // a paragraph for the embed.
  return rest.map((w) => {
    if (w.batch === batch && w.pos === from) {
      return { ...w, pos: w.index > index ? at + 1 : at };
    }
    return { ...w, pos: tr.mapping.map(w.pos, -1) };
  });
};

/** A position in the nearest text to `pos`. */
const inText = (doc: ProseMirrorNode, pos: number) =>
  Selection.near(doc.resolve(Math.max(0, Math.min(pos, doc.content.size))))
    .from;

/**
 * Inserts `node` in `tr` at the nearest text to `pos` that allows it, or,
 * in text that does not, such as a code block, in a new paragraph after
 * its block, so the block stays whole; answers where the node went, or
 * null when it found no place.
 */
const embedded = (
  tr: Transaction,
  pos: number,
  node: ProseMirrorNode,
): number | null => {
  const $pos = tr.doc.resolve(inText(tr.doc, pos));
  const index = $pos.index();
  if ($pos.parent.canReplaceWith(index, index, node.type)) {
    tr.insert($pos.pos, node);
    return $pos.pos;
  }
  const paragraph = tr.doc.type.schema.nodes.paragraph;
  const depth = $pos.depth;
  if (paragraph === undefined || depth === 0) return null;
  const after = $pos.after(depth);
  const parent = $pos.node(depth - 1);
  const at = $pos.indexAfter(depth - 1);
  if (!parent.canReplaceWith(at, at, paragraph)) return null;
  tr.insert(after, paragraph.create(null, node));
  return after + 1;
};

let batches = 0;

/**
 * Asks `place` for each of `files` and embeds each answer where the files
 * were pasted or dropped, given in `tr`, which this dispatches; the
 * person's cursor stays where they put it.
 */
const placed = (
  view: EditorView,
  tr: Transaction,
  pos: number,
  files: File[],
  place: NcFileOptions["place"],
) => {
  const batch = ++batches;
  const wait = files.map((_, index) => ({ batch, index, pos }));
  view.dispatch(tr.setMeta(key, { wait } satisfies Meta));
  files.forEach((file, index) => {
    const settle = (target: NcFileTarget | undefined) => {
      if (view.isDestroyed) return;
      const state = view.state;
      const type = state.schema.nodes.ncFile;
      const waiting = key
        .getState(state)
        ?.find((w) => w.batch === batch && w.index === index);
      const settled = { batch, index };
      // A binding that turned read-only meanwhile gets no embed.
      if (target === undefined || type === undefined || !view.editable) {
        view.dispatch(state.tr.setMeta(key, { settled } satisfies Meta));
        return;
      }
      const node = type.create({ ...target, alt: file.name });
      const tr = state.tr;
      const at = embedded(tr, waiting?.pos ?? state.selection.from, node);
      view.dispatch(
        tr.setMeta(key, at === null ? { settled } : { settled, at }),
      );
    };
    // A place that throws at once is a place that fails.
    let answer: Promise<NcFileTarget | undefined>;
    try {
      answer = place(file);
    } catch (error) {
      answer = Promise.reject(error);
    }
    answer.then(settle, () => settle(undefined));
  });
};

/** The files of a paste or a drop. */
const filesOf = (data: DataTransfer | null | undefined): File[] =>
  Array.from(data?.files ?? []);

/**
 * Whether a paste's HTML has text: Word and Excel put the text with a
 * picture of it, and the text is what the person copied. An image copied
 * in a browser has HTML with only an `<img>`.
 */
const hasText = (data: DataTransfer | null | undefined) => {
  const html = data?.getData("text/html") ?? "";
  if (html === "") return false;
  const body = new DOMParser().parseFromString(html, "text/html").body;
  return (body.textContent ?? "").trim() !== "";
};

/** The embed node: `space`, `id`, `field` and `alt`, and nothing of the file. */
export const NcFile = Node.create<NcFileOptions>({
  name: "ncFile",
  group: "inline",
  inline: true,
  atom: true,

  addOptions: () => ({
    render: () => undefined,
    place: async () => undefined,
  }),

  addAttributes: () => ({
    space: attribute("space"),
    id: attribute("id"),
    field: attribute("field"),
    alt: attribute("alt"),
  }),

  parseHTML: () => [{ tag: 'span[data-type="ncFile"]' }],

  // The HTML holds the names and the alt text; the file is only shown.
  renderHTML: ({ node, HTMLAttributes }) => [
    "span",
    mergeAttributes({ "data-type": "ncFile" }, HTMLAttributes),
    node.attrs.alt ?? "",
  ],

  renderText: ({ node }) => node.attrs.alt ?? "",

  addProseMirrorPlugins() {
    const { place } = this.options;
    // Each waiting file's place in the Y.Doc, taken before the Y.Doc
    // changes, as y-tiptap takes the selection's.
    let relative = new Map<string, Y.RelativePosition>();
    const named = (w: Waiting) => `${w.batch}/${w.index}`;
    return [
      new Plugin({
        key,
        state: {
          init: (): readonly Waiting[] => [],
          apply: (tr, waiting, _old, state) =>
            mapped(waiting, tr, (w) => {
              const sync = ySyncPluginKey.getState(state);
              const at = relative.get(named(w));
              if (sync === undefined || at === undefined) return null;
              try {
                return relativePositionToAbsolutePosition(
                  sync.doc,
                  sync.type,
                  at,
                  sync.binding.mapping,
                );
              } catch {
                return null;
              }
            }),
        },
        view: (view) => {
          const sync = ySyncPluginKey.getState(view.state);
          if (sync === undefined) return {};
          // Not in the binding's own writes of this editor's changes, which
          // run while the editor is ahead of the Y.Doc; nor when the
          // conversion fails, so a waiting place falls back to mapping.
          const before = (transaction: Y.Transaction) => {
            relative = new Map();
            if (transaction.origin === ySyncPluginKey) return;
            try {
              for (const w of key.getState(view.state) ?? []) {
                relative.set(
                  named(w),
                  absolutePositionToRelativePosition(
                    w.pos,
                    sync.type,
                    sync.binding.mapping,
                  ),
                );
              }
            } catch {
              relative = new Map();
            }
          };
          sync.doc.on("beforeTransaction", before);
          return {
            destroy: () => sync.doc.off("beforeTransaction", before),
          };
        },
        props: {
          handlePaste: (view, event) => {
            const files = filesOf(event.clipboardData);
            if (files.length === 0 || hasText(event.clipboardData)) {
              return false;
            }
            event.preventDefault();
            // As a paste does, the files replace what is selected now.
            const tr = view.state.tr.deleteSelection();
            placed(view, tr, tr.selection.from, files, place);
            return true;
          },
          handleDrop: (view, event, _slice, moved) => {
            // Moving content of this editor, an embed among it, is the
            // editor's: a browser may add an image file to such a drag.
            if (moved || view.dragging !== null) return false;
            const files = filesOf(event.dataTransfer);
            if (files.length === 0) return false;
            event.preventDefault();
            // The embeds go where the files were dropped.
            const at = view.posAtCoords({
              left: event.clientX,
              top: event.clientY,
            });
            const { state } = view;
            const pos = inText(state.doc, at?.pos ?? state.selection.from);
            const tr = state.tr.setSelection(
              Selection.near(state.doc.resolve(pos)),
            );
            placed(view, tr, pos, files, place);
            return true;
          },
        },
      }),
    ];
  },

  addNodeView() {
    const { render } = this.options;
    return ({ node }) => {
      const dom = document.createElement("span");
      dom.setAttribute("data-type", "ncFile");
      dom.contentEditable = "false";
      // What render gave for earlier attributes is not shown for later ones.
      let asked = 0;
      const show = (attrs: Record<string, string>) => {
        const target = { space: attrs.space, id: attrs.id, field: attrs.field };
        for (const [key, value] of Object.entries(target)) {
          dom.setAttribute(`data-${key}`, value ?? "");
        }
        const alt = attrs.alt ?? "";
        const now = ++asked;
        const fallback = () => {
          if (now === asked) dom.replaceChildren(document.createTextNode(alt));
        };
        let shown: ReturnType<NcFileOptions["render"]>;
        try {
          shown = render(target as NcFileTarget);
        } catch {
          shown = undefined;
        }
        if (shown instanceof Promise) {
          fallback();
          shown.then((resolved) => {
            if (now !== asked) return;
            if (resolved == null) fallback();
            else dom.replaceChildren(resolved);
          }, fallback);
        } else if (shown == null) {
          fallback();
        } else {
          dom.replaceChildren(shown);
        }
      };
      show(node.attrs);
      return {
        dom,
        update: (next) => {
          if (next.type !== node.type) return false;
          const changed = ["space", "id", "field", "alt"].some(
            (key) => next.attrs[key] !== node.attrs[key],
          );
          node = next;
          if (changed) show(next.attrs);
          return true;
        },
        ignoreMutation: () => true,
      };
    };
  },
});
