---
type: fix
tickets: [NOC-830]
introduced: 0.4.0
components: [sdk-ts]
---
## Symptom
In a browser, `nc.deleteDatabase` in one tab could fail with `invalidValue`, saying another tab owns the database, although that tab's `db.close()` had already resolved.

## When
Sometimes, when an app deleted a database right after the tab that had it open closed it.

## Cause
`db.close()` resolved as soon as the tab let go of the database's lock, before the browser had released it.

## Fix
`db.close()` now resolves only once the lock is free, so a delete that follows it is not refused.
