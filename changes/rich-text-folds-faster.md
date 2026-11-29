---
type: fix
tickets: [NOC-635]
introduced: cycle
components: [core, sdk-rust, sdk-ts]
---
## Symptom

Folding rich-text changes was slow, and each change cost more the more changes its document already held. A new device that synced one document of 10,000 changes, about six hours of typing, needed 154 s natively and 136 s in Chromium.

## When

On every rich-text change a device folds: on a new device's first sync, and on the device that writes.

## Cause

A performance problem in how the core stores a rich-text field's state.

## Fix

Performance. The same first sync now takes 40 s natively and 79 s in Chromium, and the writer's 10,000 changes take 127 s instead of 384 s. The cost per change still grows with the document, more slowly. The stored bytes, the documents and what every device reads are exactly what they were.
