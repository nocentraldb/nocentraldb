---
type: fix
tickets: [NOC-823]
introduced: 0.1.0
components: [core, sdk-rust, sdk-ts]
---
## Symptom

A device confirmed a large push slowly: each change the relay accepted was recorded in a commit of its own, so 10,000 changes took about 1.3 s to confirm on a native disk, and longer in the browser, where every commit waits for OPFS.

## When

When a device pushes many changes at once: after it wrote offline, while paused, or in a bulk import.

## Cause

The SDK recorded the relay's confirmation of each pushed change with its own SQLite statement outside a transaction, so every confirmation waited for the disk.

## Fix

The SDK records all confirmations and refusals of one push answer in one commit. Confirming 10,000 changes now takes about 0.1 s on the same disk. If the commit fails, none of the answer is kept, the changes stay unconfirmed, and the device pushes them again. Nothing on disk or on the wire changes.
