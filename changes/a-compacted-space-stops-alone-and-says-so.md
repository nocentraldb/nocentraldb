---
type: fix
tickets: [NOC-630]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom
When the relay answered a space's pull or subscribe with `compacted`, syncing stopped for every space. `db.sync.current()` then showed `offline` with no error, and the SDK reconnected and asked again forever.

## When
On a relay that moved part of a space's log into the archive, once the device's cursor of that space points before the moved range.

## Cause
The SDK treated `compacted` as a lost connection: it ended the whole connection, did not record the code, and pulled the same space first on every reconnect.

## Fix
Only that space stops: `db.sync.current().error` is `compacted`, its cursor stays, nothing of the moved range is folded, and the SDK does not ask the relay for the space again until the database is opened again. Every other space keeps syncing. Local writes to the space stay unconfirmed.
