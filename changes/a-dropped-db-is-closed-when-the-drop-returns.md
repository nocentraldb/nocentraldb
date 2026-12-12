---
type: fix
tickets: [NOC-889]
introduced: 0.1.0
components: [sdk-rust]
---
## Symptom
Reopening a database right after dropping it, in the same process, failed the first write with "the local view failed: SQLite failed: database is locked".

## When
The database synced with a relay, and the app dropped its last handle (`Db`, `Space` or a subscription) while the sync thread was in the middle of a step.

## Cause
The sync thread held the database for the length of each step. When the app's drop came during one, the sync thread closed the database itself, 2 to 15 ms after the app's drop had returned.

## Fix
Dropping the last handle stops the sync thread, waits for it to end and closes the database before the drop returns. A reopen right after finds the file free. When the last handle is dropped on the sync thread itself, for example in a waker the SDK wakes there, the drop does not wait, and the database closes once that step ends.
