---
type: breaking
tickets: [NOC-852]
components: [relay]
---
## Problem
An app had no place at the relay for files too large for a change.

## Use
The self-hosted relay (`ncdb-relay`, on SQLite) keeps a file store for each space, beside the log, as RFC 0022 describes it: a member uploads a sealed file in parts of 8 MiB that resume after a dropped connection, commits it, and any member of the space downloads it whole or by range. The relay checks each part against the hash the member announced and never reads the bytes. It counts each account's stored bytes against the `fileBytes` of its admission of version 2, and refuses new files above it with `file_quota`; every file stays readable. The SDKs use the file store in a later release.

## Migration
`ncdb_relay::Config` gains the field `file_bytes: Option<u64>`, the operator's limit for an identity whose admission names none. Rust code that builds a `Config` with a struct literal adds `file_bytes: None`, which sets no limit, or takes `Config::new` and sets the fields it needs.
