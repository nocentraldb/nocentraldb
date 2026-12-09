---
type: fix
tickets: [NOC-895]
introduced: 0.1.0
components: [sdk-rust]
---
## Symptom
While the view was being rebuilt in the background, the app's reads and writes, and the sync, could wait until the whole rebuild had ended, instead of only for one page of it.

## When
A native app opened the database with a model lock that needs a full rebuild of the view, such as after a rollback to an older version, and read or wrote before the rebuild ended.

## Cause
Between two pages, the rebuild thread only yielded and then took the database's lock again at once. The lock is not fair, so the rebuild thread almost always got it back before any thread waiting for it.

## Fix
Between two pages, the rebuild thread now gives the database to any thread waiting for it before it goes on. It waits only while a thread waits, and at most a millisecond per page of 128 changes. A rebuild nobody waits for takes no longer than before.
