---
type: fix
tickets: [NOC-1098]
introduced: 0.2.0
components: [sdk-ts]
---
## Symptom
Right after a write resolved, `db.sync.current().unconfirmed`, `db.durability.current().unconfirmed` and `space.status.current().filesWaiting` could still read the counts from before the write, for a few milliseconds. An app that asked "is anything waiting?" right after a write, for example before it let the user close the page, could get a wrong "no".

## When
In a browser and in a Tauri app, after any write: more often after a write that sets a stored file, and when the worker was busy.

## Cause
The core sent the status a write changed as events after the write's answer, so the page resolved the write before it heard the new counts.

## Fix
The core now sends the sync status, the durability, the view's report and each followed space's status that a call changed before that call's answer. When a write resolves, `current()` already counts it. Reads, such as `find`, and the calls whose answer is one of these reports keep them after their answer, so reads cost what they did and a newer report is never overwritten by an older answer.
