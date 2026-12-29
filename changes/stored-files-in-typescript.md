---
type: breaking
tickets: [NOC-853]
components: [sdk-ts]
---
## Problem

A TypeScript app could keep a file only inline, at most 256 KiB in the log. An app that imports photos or scans had no place for their originals: `nc.file()` without `inline: true` was refused by `ncdb model build`.

## Use

`nc.file()` declares a stored file of up to 1 GiB, kept beside the log and loaded by each device when it needs it. `space.files.add` seals the bytes, a `Uint8Array` or a `Blob` such as a picked `File`, and returns the file to write; a read gives it back as `{ id, name, type, size }`.

```ts
export const model = nc.model({
  images: nc.collection({ title: nc.string(), original: nc.file() }),
});

const original = await space.files.add(picked, { name: picked.name, type: picked.type });
await space.create(model.images, { title: "Whiteboard", original });

const image = await space.get(model.images, id);
if (image?.original) {
  const file = await space.files.open(image.original);
  if (file.state === "remote") await space.files.keep(image.original);
  show(await (await space.files.open(image.original)).blob());
}
```

`space.files.open` answers the file's state from this device's copy without waiting for the network: `"here"`, `"remote"`, `"fetching"`, `"waiting"`, `"erased"` or `"damaged"`. `keep` loads a file and keeps it, `release` deletes this device's copy, `info` gives what an app's cache needs, `save` writes a file into a `WritableStream` without keeping it, and `subscribe` follows a file's state. `db.files.localSize()` and `db.files.subscribe` cover every space; `nc.open({ files: "all" })` keeps every file, and `space.status` reports `filesWaiting` and `fileQuota`. The file's key stays inside the SDK. Stored files work in a Tauri app and in a database in memory; a database in a browser refuses `add` with `storageUnavailable` until the browser's file store is built.

## Migration

Apps need no change: `ncdb model build` refused `nc.file()` without `inline: true` until now, so no working model declares a stored file yet.

TypeScript code sees one change in the type of `nc.file`. `nc.file()` is now typed for a stored file and `nc.file({ inline: true })` for an inline file, so a call whose option is a boolean known only at run time, such as `nc.file({ inline: flag })`, no longer type-checks: write `inline: true` where the field holds an inline file.
