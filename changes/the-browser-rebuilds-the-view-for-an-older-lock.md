---
type: fix
tickets: [NOC-778]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom

In the browser, a tab that opened its database with an older `model.lock.json` than the one the view was built for kept the newer lock's computed fields and views, and `db.view` reported a rebuild of the view as running for as long as the tab kept the database open.

## When

In the browser, when a tab with an older lock takes the database over from a tab with a newer one, or after a rollback of the app to an older version.

## Cause

The view rebuilds by the app's lock in the background. Natively a thread of the SDK runs that rebuild; in the browser, where the SDK starts no thread, nothing ran it. Once it runs, a rebuild can end before the page listens to the worker's events, and the page dropped the event that said so.

## Fix

In the browser the rebuild runs on the worker's event loop, a page of the log at a time, and gives the worker's other messages a turn between pages, so reads and writes go on while it runs. When `open` reports a rebuild, the page reads the view's report again once it listens.
