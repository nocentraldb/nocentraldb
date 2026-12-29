---
type: feature
tickets: [NOC-853]
components: [core, sdk-rust, sdk-ts]
---
## Problem

A rich-text document could not show a file: Markdown with an image was refused, so an import of notes with images had to drop them or write a placeholder.

## Use

A file in a note is an embed, an `ncFile` node that names an object and its file field. It reads as `![alt](ncdb:<space id>/<object id>/<field>)` in Markdown, for an image and for any other file alike, and `nc.richText.fromMarkdown` (`RichText::from_markdown` in Rust) writes that form back as the node, so an import writes each file's object first and then the note that embeds it:

```ts
const [image] = (await space.create(model.images, { original })).ids;
await space.create(model.notes, {
  body: nc.richText.fromMarkdown(`The plan:\n\n![Whiteboard](ncdb:${space.id}/${image}/original)`),
});
```

The embed holds no reference and no key: what the note shows of the file, a preview or a link, is the app's. An image with any other URL stays refused with `invalidValue`.
