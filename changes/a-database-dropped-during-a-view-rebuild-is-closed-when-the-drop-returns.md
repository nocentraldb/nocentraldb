---
type: fix
tickets: [NOC-893]
introduced: 0.1.0
components: [sdk-rust]
---
## Symptom
Reopening a database right after dropping it, in the same process, could fail with "database is locked" while the view was being rebuilt.

## When
The app opened the database with a model lock that needs a full rebuild of the view, such as after a rollback to an older version, and dropped its last handle (`Db`, `Space` or a subscription) before the rebuild ended.

## Cause
The rebuild thread held the database for the length of each page. When the app's drop came during one, the rebuild thread closed the database itself, after the app's drop had returned.

## Fix
Dropping the last handle stops the rebuild between two pages, waits for it and closes the database before the drop returns, as it already did for the sync thread. The rebuild starts again at the next open. When the last handle is dropped on one of the SDK's own threads, for example in a waker the SDK wakes there, the drop does not wait, and the database closes once that thread's step ends.
