---
type: fix
tickets: [NOC-921]
introduced: 0.1.0
components: [sdk-rust]
---
## Symptom

In a Rust app, the stream `db.sync().subscribe()` kept showing changes as unconfirmed after the relay had confirmed them, when another handle of the same database had pushed them. An app that waited on the stream for `unconfirmed` to reach 0 kept waiting.

## When

When another handle of the same database file syncs and the relay confirms its changes, while the subscribed handle changes nothing itself.

## Cause

The stream woke only when its own handle changed something, and read the counts it held in memory, without the relay answers another handle wrote to the shared file.

## Fix

The stream now reads the relay answers that another handle recorded, and looks again for them every 500 ms, on a thread of the SDK, so the app needs no runtime for it. The new unconfirmed count comes shortly after the other handle's push is confirmed. When nothing else committed to the file, a look costs one SQLite pragma per stream. Nothing changes on disk or on the wire.
