---
type: feature
tickets: [NOC-853]
components: [sdk-rust]
---
## Problem
A stored file's field (`nc.file()`) read as unset in the Rust SDK, and an app could not add a file up to 1 GiB to the member's store or set it in a write.

## Use
`space.files().add(reader, FileMeta::new(size).name("whiteboard.jpg").media_type("image/jpeg"))` seals the file into the member's store, beside the database in `<database file>-files`, and returns a `File` to set in a write, at create or by an update; `get::<File>` reads it back as its id, name, media type and size. `space.files().open(&file)` answers its state at once, `space.files().reader(&file)` opens its bytes, `space.files().info(&file)` gives its size, whether it is local and when it was last opened, and `db.files().local_size()` the bytes of every local file. Uploading, loading from the relay and the browser come next.
