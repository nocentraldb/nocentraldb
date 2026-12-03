---
type: fix
tickets: [NOC-719]
introduced: 0.1.0
components: [core, sdk-rust, sdk-ts]
---
## Symptom

An app that opened its database with an older `model.lock.json`, after a newer one had opened it, read fields only the newer lock declares, such as a `note` field added in the newer version, and could query indexes only the newer lock declares.

## When

After a rollback of the app to an older version, or in the browser when a tab with the older lock takes the database over from a tab with the newer one. Natively it lasted until the view's background rebuild finished; in the browser, where that rebuild does not run yet, it lasted as long as the tab kept the database open.

## Cause

While the view rebuilds by the older lock, the old tables serve the app, and the SDK read them by the newer lock's model instead of the app's own.

## Fix

The SDK reads and queries by the app's own lock, as far as the serving tables hold it alike. Fields the older lock does not know stay in the database as parked data, as RFC 0005 says for an old client, and are read again once the app upgrades.
