---
type: fix
tickets: [NOC-915]
introduced: 0.1.0
components: [core, sdk-rust]
---
## Symptom

A second handle that opened the same database in the same process, beside a handle that syncs, kept counting changes as confirmed after the relay started a new epoch, while the syncing handle counted them as unconfirmed again.

## When

When the relay was restored and started a new epoch, and the syncing handle forgot its relay positions on reconnecting.

## Cause

`db.sync().current()` read again only the relay's answers for the changes the handle still counted as unconfirmed. It did not notice that the other handle had forgotten the positions of the changes it counted as confirmed.

## Fix

When `db.sync().current()` sees that another connection kept a new relay epoch, the handle forgets its confirmations too and reads the relay's answers of the new epoch for every change. Nothing changes on disk or on the wire.
