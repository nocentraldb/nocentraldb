---
type: breaking
tickets: [NOC-803]
components: [core, sdk-rust, sdk-ts]
---
## Problem

An app had no place for a file. An app that imports notes with images had to write a placeholder where each image was, and an app could not keep a preview, a thumbnail or an icon with its data.

## Use

`nc.file({ inline: true })` declares a field that holds one file of at most 256 KiB. The file is in the space's log, so every member holds it and reads it without the network, also offline. It merges as a basic value, so the last writer wins, and it can be personal, so erasing the person makes every version of it unreadable. No index can use it.

```ts
export const model = nc.model({
  images: nc.collection({
    note: nc.link("notes"),
    preview: nc.file({ inline: true }),
  }),
});

await space.create(model.images, {
  note,
  preview: { bytes: await makePreview(original), name: "whiteboard.webp", type: "image/webp" },
});
const image = await space.get(model.images, id);
show(image?.preview?.bytes); // { bytes, name, type, size }
```

In TypeScript the bytes are a `Uint8Array`, and `type` is `"application/octet-stream"` when left out. In Rust the value is `nocentraldb::InlineFile`: `InlineFile::new(bytes, "image/webp")?.name("whiteboard.webp")`, written with `Value::from` and read with `get::<InlineFile>`. A file above 256 KiB is refused with `fileTooLarge` (`ErrorCode::FileTooLarge`), and nothing is written. Replacing or clearing a file leaves the old bytes in the log, as every overwritten value stays.

`nc.file()` without the option declares a stored file, which is not built yet: `ncdb model build` refuses it.

## Migration

Apps need no change: nothing that worked before changes meaning, and no existing field changes its type.

TypeScript code that names the SDK's write types sees one change. The type of what a write takes for a field now has a case for an inline file, so the declaration of a write's values reads differently, though every field it typed before takes the same values as before.
