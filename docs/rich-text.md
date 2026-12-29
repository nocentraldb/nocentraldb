# Rich text for editors and agents

A rich-text field holds a shared document. A person edits it in an editor, and an agent edits it by quoting the Markdown it read. Each writes on its own copy, and every member's copy merges both, so a person keeps typing while an agent changes another sentence ([RFC 0013](rfc/0013-rich-text.md)). This guide uses the TypeScript SDK in the browser, set up as [Getting started in the browser](getting-started-browser.md) shows; the Rust SDK has the same calls.

What a rich-text field does not do: it cannot be personal or indexed, and for now only members of the account that created a space write its rich text. A member of another account reads it, and its writes are refused with `richTextOtherAccount`.

## The field

The field declares its vocabulary: the nodes and marks its editor uses, beyond ProseMirror's own `doc` and `text`. A later model may add names, never remove one:

```ts model.ts
import { nc } from "@nocentraldb/sdk";

export const model = nc.model({
  notes: nc.collection({
    title: nc.string(),
    body: nc.richText({
      vocabulary: {
        nodes: ["paragraph", "heading", "mention", "ownerRules"],
        marks: ["bold", "link"],
      },
    }),
  }),
  people: nc.collection({ name: nc.string() }),
});
```

A create writes the first document from Markdown. A mention stores only the target's space and id, never the name, so erasing the person reaches it:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "notes" });
const project = await db.spaces.create();

const [person] = (await project.create(model.people, { name: "Siggi" })).ids;
const { ids } = await project.create(model.notes, {
  title: "Plan",
  body: nc.richText.fromMarkdown(
    `## Plan\n\nOwner: [@](ncdb:${project.id}/${person})\n\nAsk about it.\n\nWe ship on **Friday**.`,
  ),
});
console.log(ids);
```

`fromMarkdown` writes only into a field that holds no content; on one that does, the write is refused with `richTextNotEmpty`, since replacing a document others edit would overwrite their edits.

A file embedded in the text, an `ncFile` node that names an object and its file field, reads as `![alt](ncdb:<space id>/<object id>/<field>)`, for an image and for any other file alike, and `fromMarkdown` writes that form back as the node; what the note shows of the file, a preview or a link, is the app's ([RFC 0022, "How rich text shows a file"](rfc/0022-files-and-images.md#how-rich-text-shows-a-file)).

## An editor

`space.richText` opens a binding on the field: a `Y.Doc` the SDK keeps in step with what other members write, and writes as one change at each pause in typing. `ncEditor` from `@nocentraldb/tiptap` builds a TipTap editor on it, checks the editor's extensions against the vocabulary, and rebuilds the editor when a new kind of node arrives; its `NcMention` shows the name your app's `label` gives ([RFC 0013, "An editor: the binding"](rfc/0013-rich-text.md#an-editor-the-binding)). `NcFile` embeds a file: it shows what your app's `render` gives for the object and field an embed names, such as a preview or a link, and the alt text until then; a pasted or dropped file goes to your app's `place`, which creates the file's object where your app chooses and answers `{ space, id, field }`, and the editor embeds it where the file was pasted or dropped, or nothing when `place` answers nothing. When `place` fails the editor embeds nothing and your app tells the person; an editor closed or rebuilt before `place` answers embeds nothing either, and the object stays without an embed ([RFC 0022, "How rich text shows a file"](rfc/0022-files-and-images.md#how-rich-text-shows-a-file)). A field whose editor uses it lists `ncFile` in its vocabulary. The app installs `yjs`, an optional peer dependency of the SDK.

### Tell the person what the editor can do

The binding's status says whether the editor shows the whole field and whether what the person types is stored. Follow it, and tell the person:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "notes" });
const [entry] = await db.spaces.list();
const noteId = new URLSearchParams(location.search).get("note") ?? "";

if (entry) {
  const project = await db.spaces.get(entry.id);
  const body = await project.richText(model.notes, noteId, "body");
  const banner = document.querySelector("#banner");
  const stop = body.onStatus((status) => {
    if (banner === null) return;
    if (status.status === "notSaved") {
      banner.textContent = `Not saved yet (${status.code}). We keep trying.`;
    } else if (status.status === "readOnly" && status.reason === "notMember") {
      banner.textContent = "You are no longer a member of this space.";
    } else if (status.status === "readOnly") {
      banner.textContent = `Read only${status.reason ? ` (${status.reason})` : ""}.`;
    } else {
      banner.textContent = "";
    }
  });
  document.querySelector("#retry")?.addEventListener("click", () => {
    void body.retry();
  });
  addEventListener("pagehide", () => {
    stop();
    void body.close();
  });
}
```

- **`"notSaved"`** with `status.code`: the editor shows edits the core has not stored. With `storageFull` or `storageFailed` the disk or the browser's quota was full; the binding keeps the edits and writes them again on the next edit, on `retry()`, when the page is hidden or at `close()`, which rejects while they cannot be stored. With `richTextForeignUpdate` the app applied an update made by another `Y.Doc`, which no member could fold, so the binding reloaded its document without it. The binding goes back to its status before at its next accepted write.
- **`"readOnly"`** with `status.reason`: the person may not change the field. A reader's binding reports no reason; one for a member of another account reports `richTextOtherAccount`. When the core refused one of the binding's writes, the reason is the refusal's code, such as `notMember`, `notAllowed` or `tooLarge`, and the binding loads its document again from the core.
- **`"notFullyShown"`** with its reason: the document holds names the vocabulary does not declare, such as a node a newer version of the app added, or the binding's guard refused an edit.

`packages/sdk/test/richTextNotSaved.test.ts` covers `notSaved`, `retry()` and `close()`, and `packages/sdk/test/richTextRefusedReason.test.ts` the reason of a refused write.

## An agent edits by quoting

An agent reads the field as Markdown with a version, then quotes what it read and gives what replaces it. The quote is looked up in the version the agent read, and the edit merges with everything written since, so a person typing in the same sentence loses nothing ([RFC 0013, "An agent: anchored edits"](rfc/0013-rich-text.md#an-agent-anchored-edits)):

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "agent" });
const [entry] = await db.spaces.list();
const noteId = new URLSearchParams(location.search).get("note") ?? "";
const personId = new URLSearchParams(location.search).get("person") ?? "";

if (entry) {
  const project = await db.spaces.get(entry.id);
  const body = await project.readRichText(model.notes, noteId, "body");
  await project.update(model.notes, noteId, {
    body: nc.richText.edit(body.version, [
      {
        quote: "We ship on **Friday**.",
        replacement: "We ship on **Monday**, after the review.",
      },
      // A mention in the middle of a sentence: the quote runs from the
      // start of the run to beyond where the mention goes.
      {
        quote: "Ask about",
        replacement: `Ask [@](ncdb:${project.id}/${personId}) about`,
      },
      { append: "A closing line." },
    ]),
  });
}
```

`{ quote, replacement }` replaces the quote, `{ after, insert }` adds blocks after the top-level block that holds the end of the quote, and `{ append }` adds blocks at the end. The edits of one call apply in order, as one change. A quote must occur exactly once in the Markdown read: a missing one is refused with `anchorNotFound`, one found twice with `anchorAmbiguous`, and one whose end falls inside markup, such as between `**` and its text, with `anchorInsideMarkup`. The database keeps a version for 10 minutes after its last use; an older one is refused with `versionExpired`, and the agent reads again. A refused edit writes nothing, and its message never holds the quote.

A mention or a hard break in the middle of a run of text splits the run, and the core rewrites the characters on one side of it. It does so only when that side lies inside the quote, so it never rewrites text the agent did not quote: `{ quote: "Ask about", replacement: "Ask [@](ncdb:…) about" }` rewrites only `Ask `. A quote whose text reaches outside the run on both sides of the mention is refused with `editNotSupported`; quote the text on one side whole, up to the block's start or end, or to the nearest mention, hard break or tag. A person's concurrent keystrokes on the rewritten side may land on the other side of the mention. `crates/ncdb-core/tests/rich_text_anchor/split.rs` covers these cases.

### A node without content

An app's editor may declare a block node without content or attributes, such as a marker `ownerRules`. The Markdown shows it as its empty tag, `<ownerRules></ownerRules>`, on its own where a block may stand. When the field's vocabulary declares the name, a first document writes it from that tag, and an agent's edit may add, move or drop it. Here the agent drops it from the middle and appends it at the end, which moves it:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "agent" });
const project = await db.spaces.create();

const [note] = (
  await project.create(model.notes, {
    title: "Rules",
    body: nc.richText.fromMarkdown("Intro.\n\n<ownerRules></ownerRules>\n\nOutro."),
  })
).ids;
if (note !== undefined) {
  const body = await project.readRichText(model.notes, note, "body");
  await project.update(model.notes, note, {
    body: nc.richText.edit(body.version, [
      {
        quote: "Intro.\n\n<ownerRules></ownerRules>\n\nOutro.",
        replacement: "Intro.\n\nOutro.",
      },
      { append: "<ownerRules></ownerRules>" },
    ]),
  });
}
```

A replacement, an `after` and an `append` may each add the tag. A tag of a name the vocabulary does not declare, an inline tag, and a tag with attributes or content stay refused: with `invalidValue` in a first document, with `editNotSupported` in an edit. Other HTML in a replacement, and an edit of the text inside a tag, are refused with `editNotSupported` too; quote around the tag instead. `crates/ncdb-core/tests/rich_text_from_markdown_nodes.rs` covers the first document, and `crates/ncdb-core/tests/rich_text_anchor/nodes.rs` the edits.

## Where to go next

- [RFC 0013](rfc/0013-rich-text.md) describes the field, the binding and anchored edits, with what each does not do.
- [Getting started in the browser](getting-started-browser.md) sets up the database these snippets open.
