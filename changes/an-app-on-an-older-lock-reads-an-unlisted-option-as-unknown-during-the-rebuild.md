---
type: fix
tickets: [NOC-944]
introduced: 0.1.0
components: [core, sdk-rust, sdk-ts]
---
## Symptom

An app that opened its database with an older `model.lock.json`, after a newer one had opened it, read a choice option only the newer lock lists as a plain known string. In Rust, `get::<&str>("status")` gave `"shipped"`, an option the app's own lock does not list. A write of that option was accepted too.

## When

After a rollback of the app to an older version, or in the browser when a tab with the older lock takes the database over from a tab with the newer one. Natively it lasted until the view's background rebuild finished; in the browser, where that rebuild does not run yet, it lasted as long as the tab kept the database open.

## Cause

While the view rebuilds by the older lock, the SDK reads the old tables by the fields the app's lock names, but with the newer lock's field types, and so with the newer lock's list of options.

## Fix

The read takes the app's own options for each choice and set of choices. An option the app's lock does not list reads as it does once the rebuild is done: as an unknown option (RFC 0005, "What old clients do").
