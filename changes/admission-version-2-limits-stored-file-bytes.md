---
type: feature
tickets: [NOC-852]
components: [relay, core]
---
## Problem
An app's backend could not limit how many bytes of stored files an account's spaces keep at the relay.

## Use
An admission of version 2, `ncdb-admit-2:`, carries `fileBytes` beside `spaces`: `Admission::sign_with_file_bytes(&key, relay_id, identity, until, spaces, file_bytes)` in Rust. The relay and the SDKs accept both versions, and the relay records the limit; an admission of version 1 sets none, as before. An older relay and an older SDK refuse version 2, so upgrade the relay first, then every client's SDK, and issue admissions of version 2 only once every client in use reads them; until then keep issuing version 1.
