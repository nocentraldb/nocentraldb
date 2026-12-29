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
// when `place` answers nothing.
import { mergeAttributes, Node } from "@tiptap/core";
import { Plugin, TextSelection } from "@tiptap/pm/state";
import type { EditorView } from "@tiptap/pm/view";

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
  /** Creates the object of a pasted or dropped file and answers its target; nothing embeds nothing. */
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

/** Embeds what `place` answers for each of `files`, at the selection as each answer comes. */
const placed = (
  view: EditorView,
  files: File[],
  place: NcFileOptions["place"],
) => {
  for (const file of files) {
    place(file).then(
      (target) => {
        if (target === undefined || view.isDestroyed) return;
        const type = view.state.schema.nodes.ncFile;
        if (type === undefined) return;
        const node = type.create({ ...target, alt: file.name });
        view.dispatch(view.state.tr.replaceSelectionWith(node));
      },
      () => {},
    );
  }
};

/** The files of a paste or a drop. */
const filesOf = (data: DataTransfer | null | undefined): File[] =>
  Array.from(data?.files ?? []);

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
    return [
      new Plugin({
        props: {
          handlePaste: (view, event) => {
            const files = filesOf(event.clipboardData);
            if (files.length === 0) return false;
            event.preventDefault();
            placed(view, files, place);
            return true;
          },
          handleDrop: (view, event) => {
            const files = filesOf(event.dataTransfer);
            if (files.length === 0) return false;
            event.preventDefault();
            // The embeds go where the files were dropped.
            const at = view.posAtCoords({
              left: event.clientX,
              top: event.clientY,
            });
            if (at !== null) {
              view.dispatch(
                view.state.tr.setSelection(
                  TextSelection.create(view.state.doc, at.pos),
                ),
              );
            }
            placed(view, files, place);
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
            if (resolved === undefined) fallback();
            else dom.replaceChildren(resolved);
          }, fallback);
        } else if (shown === undefined) {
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
