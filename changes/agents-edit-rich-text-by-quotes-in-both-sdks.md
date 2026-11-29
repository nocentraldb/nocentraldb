---

type: feature
tickets: [NOC-464]
components: [core, sdk-rust, sdk-ts]
---

## Problem

An agent could read a rich-text field as Markdown, but the SDKs gave it no way to change part of the document: it could only write a whole first document into an empty field, so it could not make a focused edit while a person kept typing.

## Use

Read the field with a version, then quote the Markdown you read and give what replaces it:

```ts
const body = await space.readRichText(model.notes, noteId, "body");
await space.update(model.notes, noteId, {
  body: nc.richText.edit(body.version, [
    {
      quote: "We ship on **Friday**.",
      replacement: "We ship on **Monday**, after the review.",
    },
    { after: "Outro.", insert: "A closing line." },
  ]),
});
```

In Rust, `space.read_rich_text("notes", id, "body")` and `RichTextEdit::at(&body.version).replace(..).insert_after(..).append(..)`, written with `Value::from(edit)`. The edit merges with everything written since the read. `{ after, insert }` adds its blocks after the top-level block that holds the end of the quote. The database holds a version for 10 minutes from its last use. A refusal writes nothing and names its case: `anchorNotFound`, `anchorAmbiguous`, `anchorInsideMarkup`, `versionExpired` or `editNotSupported`. Editing text inside an HTML tag, HTML in a replacement, and a mention or hard break in the middle of a run of text stay refused with `editNotSupported`.
