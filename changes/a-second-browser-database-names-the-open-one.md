---
type: fix
tickets: [NOC-1032]
introduced: 0.1.0
components: [sdk-ts]
---
## Symptom

In a browser, `nc.open` of a second database while another one was open, such as an account database opened for pairing beside the app's own, failed with `storageFailed` and the text "the database cannot be opened: another tab holds it, or …", though no other tab held it.

## When

When a page, or another tab of the same origin, already had a database open on OPFS under another name.

## Cause

The browser keeps the OPFS storage of all databases of an origin in one pool, and the worker of the open database holds it. The text named only another tab holding the same database.

## Fix

The open, and `nc.deleteDatabase`, still fail with `storageFailed`. When the browser refused because another worker holds the storage, and another database of the origin is open, the text now names that database and says to close it first. Any other refusal of the browser, such as a full quota, keeps the browser's reason. When the SDK cannot tell which database holds the storage, the text names both causes, another tab holding this database or another database of the origin, with what to do for each. Once the other database is closed, the second one opens. A database opened with `inMemory: true` needs no OPFS and opens beside it.
