---
type: fix
tickets: [NOC-776]
introduced: 0.1.0
components: [sdk-ts]
---
## Symptom
In the browser, a value the SDK follows that changed every time the core looked at it froze the database: reads, writes and `db.close()` waited behind the core's event loop for seconds, or for good. NOC-742 removed the one such value known, a provisional erasure's age; this fix keeps any other from freezing the database the same way.

## When
Only while a followed value changes on every look. No value the SDK follows does so since NOC-742.

## Cause
The browser worker's core gave the database's events to the page in a loop that never let the worker take its next message while events were ready, so a call sent meanwhile was not even read.

## Fix
The loop lets the worker take its waiting messages after each turn whose events were already ready. Events still all reach the page, in order. A write's events reach the page as fast as before.
