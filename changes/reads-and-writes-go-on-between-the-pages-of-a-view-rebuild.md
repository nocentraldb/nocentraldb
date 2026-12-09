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
The rebuild thread now rests for a millisecond between two pages, so a thread waiting for the database takes its turn there. A rebuild takes about a millisecond longer per page of 128 changes.
