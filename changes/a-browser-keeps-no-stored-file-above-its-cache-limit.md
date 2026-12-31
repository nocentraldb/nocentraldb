---
type: feature
tickets: [NOC-1084]
components: [sdk-rust, sdk-ts]
---
## Problem
A browser sealed every stored file of up to 1 GiB into its own storage before it went up, so a large original filled the browser's quota, which can hold less than that, and failed with `storageFull`.

## Use
A browser keeps no stored file above `fileCacheLimit`, 100 MiB unless the app sets another. `space.files.add` of a larger `Blob` or `Uint8Array` seals it as it reads it and uploads each part as it goes, with no copy in the browser's storage, and returns the file once the relay committed it. The file then reads `"remote"` on that device, and the app opens it with `save`:

```ts
const db = await nc.open({ model, lock, relay, fileCacheLimit: 200 * 1024 * 1024 });
const file = await space.files.add(picked); // a File above the limit goes up now
await space.update(model.videos, id, { original: file });
await space.files.save(file, await showSaveFilePicker().then((h) => h.createWritable()));
```

Such an `add` needs the relay: offline, or when the upload breaks and does not resume, it fails with `unavailable`; a commit the relay refuses for the quota fails with `fileQuota`; a file that changed while it was read fails with `invalidValue`. Nothing is written then, and a closed or reloaded tab ends the upload; the next `add` starts again. Write such a file right after `add` resolves: until stored files can be deleted, one above the limit that no write sets stays on the relay and counts against the quota. `space.files.keep` of a file above the limit fails with the new code `notCacheable` (`ErrorCode::NotCacheable` in Rust), and `files: "all"` skips such files. The limit applies in a browser only: natively and in a Tauri app a device keeps any file.
