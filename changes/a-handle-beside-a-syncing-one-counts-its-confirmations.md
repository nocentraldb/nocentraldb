---
type: fix
tickets: [NOC-913]
introduced: 0.1.0
components: [core, sdk-rust]
---
## Symptom

A second handle that opened the same database in the same process, beside a handle that syncs, kept counting changes the relay had already confirmed as unconfirmed. A wait for every change to be confirmed on that handle stalled until the database was opened again.

## When

When one handle syncs and the relay confirms changes that the other handle read as unconfirmed when it opened. A second handle without a relay stalled every time; one that syncs too stalled when its sync started while the first handle recorded the confirmations.

## Cause

Each handle keeps the counts of unconfirmed and refused changes in memory and updated them only for the relay answers it recorded itself. It never read the answers another handle wrote to the shared file.

## Fix

`db.sync().current()` now checks whether another connection committed to the file since it last looked, and if so reads the relay's answers again for the changes the handle still counts as unconfirmed. When nothing else committed, the check costs one SQLite pragma. Nothing changes on disk or on the wire.
