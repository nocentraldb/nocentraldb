---
type: fix
tickets: [NOC-755]
introduced: 0.1.0
components: [core, sdk-rust, sdk-ts]
---
## Symptom

A device caught up on another device's changes slowly: in a Chromium tab on four cores, 5,000 small changes took 38 s to become readable after the device synced again, about 130 changes a second.

## When

When a device syncs after another device wrote many changes: after it was offline, paused or closed, or when it opens a space for the first time.

## Cause

The SDK folded each change the relay served in a SQLite transaction of its own and recorded its relay position in another, so every change waited for the disk twice. In the browser, each of those commits waits for OPFS.

## Fix

The SDK folds each page of up to 256 changes the relay serves and records their positions in one commit. The same 5,000 changes are now readable after about 6 s, about 870 changes a second, and the first of them after 0.2 s. Each change still folds or fails on its own; a crash during a page keeps none of that page, and the device pulls it again. Nothing on disk or on the wire changes.
