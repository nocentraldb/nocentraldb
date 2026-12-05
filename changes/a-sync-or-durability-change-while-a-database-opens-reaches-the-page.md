---
type: fix
tickets: [NOC-783]
introduced: 0.2.0
components: [sdk-ts]
---
## Symptom

`db.sync.current()` or `db.durability.current()` could show an old state right after `nc.open`, such as `offline` while the database was already connected, and kept it until the next change.

## When

When the sync status or the durability changed in the short time after the core answered the open and before the SDK listened to its events, while it read this member's id for `db.member`.

## Cause

The SDK listened to the core's events only after it had read the member's id. A state the core reported in between found no listener and was dropped.

## Fix

The SDK listens from the moment the core answers the open and keeps what the core reports until the database is ready, so `current()` gives the newest state. A state reported before the open's answer is still dropped, since the answer carries a newer one. A space's status was never affected: a space handle asks for its status when it is made.
