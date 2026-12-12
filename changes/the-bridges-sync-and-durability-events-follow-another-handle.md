---
type: fix
tickets: [NOC-914]
introduced: 0.1.0
components: [core, sdk-ts]
---
## Symptom

In a Tauri app or a page, the sync status and the durability that the TypeScript SDK follows kept showing changes as unconfirmed after the relay had confirmed them, when another handle of the same database had pushed them.

## When

When another handle of the same database file syncs and the relay confirms its changes, while the SDK's handle changes nothing itself.

## Cause

The bridge's events woke only when their own handle changed something, and read the counts they held in memory, without the relay answers another handle wrote to the shared file.

## Fix

The events now read the relay answers that another handle recorded, and look again for them every 500 ms. The new unconfirmed count reaches the SDK shortly after the other handle's push is confirmed. When nothing else committed to the file, a look costs one SQLite pragma per followed report. Nothing changes on disk or on the wire.
