---
type: feature
tickets: [NOC-853]
components: [sdk-rust]
---
## Problem
A stored file the Rust SDK wrote stayed on the writing device: the relay never received it, so no other member could load it.

## Use
Nothing to call: before a space pushes, the SDK uploads every stored file a write set in it that the relay has not committed, a few parts at a time, and resumes a broken upload from the parts still missing, so a member that receives the change can load the file at once. When the relay refuses a file itself, for the quota above all, the change goes up anyway and the file waits for the space's next push; a failure on the way, such as a lost network, holds the space's push until the file goes up. `space.status().current()` gives `files_waiting` and `file_quota`. A file no write sets never goes up. Loading a file from the relay comes next.
