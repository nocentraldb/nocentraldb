---
type: fix
tickets: [NOC-694]
introduced: 0.1.0
components: [core, sdk-rust, sdk-ts]
---
## Symptom
Opening a database that already holds many changes spent a growing share of its time starting sync, before `nc.open` resolved. In Chromium it took about 120 ms with 10,000 changes and about 670 ms with 50,000, more than linear in the number of changes.

## When
Every open of an existing database with a relay, natively and in the browser. It weighed most in the browser, whose database keeps a small page cache.

## Cause
To start syncing, the database read the changes the relay had refused and each space's cursor from the log table, walking a space's rows through an index and looking each one up at a random place in the table. Once the log outgrew the page cache, each lookup read from storage.

## Fix
Sync start now takes the refused changes from the log the open already holds in memory, and reads every space's cursor in one pass over the log table, in its stored order.
