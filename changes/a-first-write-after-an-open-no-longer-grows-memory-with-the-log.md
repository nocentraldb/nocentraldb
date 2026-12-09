---
type: fix
tickets: [NOC-820]
introduced: 0.1.0
components: [core, sdk-rust, sdk-ts]
---
## Symptom

The first write into a space after its database opened grew the core's memory by about 65 bytes for every change in the space's log, and kept it while the space stayed open: 0.6 MB at 10,000 changes, 13 MB at 200,000, for one write.

## When

On every device, natively and in the browser, at the first write into a space after the database opened, in proportion to the number of changes in that space's log. It mattered most for long logs of small changes.

## Cause

To learn the heads and the highest clock that the next change takes, the first write opened every change of the log once and kept a node with its dependencies for each of them.

## Fix

The first write still opens each change once, but keeps only the heads and the highest clock, so what it keeps no longer grows with the log. A revocation that un-folds a change written before the open makes the next write count the log once more. Nothing on disk or on the wire changes.
