---
type: breaking
tickets: [NOC-852]
components: [relay, core]
---
## Problem
An app's backend could not limit how many bytes of stored files an account's spaces keep at the relay.

## Use
An admission of version 2, `ncdb-admit-2:`, carries `fileBytes` beside `spaces`: `Admission::sign_with_file_bytes(&key, relay_id, identity, until, spaces, file_bytes)` in Rust. The relay and the SDKs accept both versions, and the relay records the limit. A later admission of version 2 replaces it, and one of version 1 leaves it as it is, so raise or lower a limit with an admission of version 2; an identity that never had one of version 2 has no limit of its own, as before. An older relay refuses version 2 as `malformed`; an SDK that does not read version 2 takes its text for no admission: from 0.6.0-alpha.10 on the new space's genesis shows `admission_invalid` in `space.status().refused`, and before it `not_allowed`. So upgrade the relay first, then every client's SDK, and issue admissions of version 2 only once every client in use reads them; until then keep issuing version 1.

## Migration
`ncdb_core::admission::Admission`, and `ncdb_relay`'s `Admitted` and `AdmissionRecord`, gain the field `file_bytes: Option<u64>`. Rust code that builds one of them with a struct literal adds `file_bytes: None` for an admission of version 1:

```rust
let record = AdmissionRecord { until, spaces, key, file_bytes: None, created };
```
