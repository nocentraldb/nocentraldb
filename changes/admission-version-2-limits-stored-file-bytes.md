---
type: feature
tickets: [NOC-852]
components: [relay, core]
---
## Problem
An app's backend could not limit how many bytes of stored files an account's spaces keep at the relay.

## Use
An admission of version 2, `ncdb-admit-2:`, carries `fileBytes` beside `spaces`: `Admission::sign_with_file_bytes(&key, relay_id, identity, until, spaces, file_bytes)` in Rust. The relay accepts both versions and records the limit; an admission of version 1 sets none, as before. Upgrade the relay before the backend issues admissions of version 2: an older relay refuses them.
