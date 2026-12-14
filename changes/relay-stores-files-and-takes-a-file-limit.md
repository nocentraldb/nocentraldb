---
type: feature
tickets: [NOC-852]
components: [relay, core]
---
## Problem
An app had no place at the relay for files too large for a change, and an app's backend could not limit how many bytes of files an account's spaces keep at the relay.

## Use
The self-hosted relay (`ncdb-relay`, on SQLite) keeps a file store for each space, beside the log, as RFC 0022 describes it: a member uploads a sealed file in parts of 8 MiB that resume after a dropped connection, commits it, and any member of the space downloads it whole or by range. The relay checks each part against the hash the member announced and never reads the bytes. The SDKs use it in a later release.

An app's backend limits an account's stored file bytes with an admission of version 2, `ncdb-admit-2:`, which carries `fileBytes` beside `spaces`: `Admission::sign_with_file_bytes(&key, relay_id, identity, until, spaces, file_bytes)` in Rust. An admission of version 1 sets no limit, as before. Above the limit, the relay refuses new files with `file_quota`; every file stays readable.
