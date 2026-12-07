---
type: fix
tickets: [NOC-855]
introduced: 0.1.0
components: [core, sdk-rust, sdk-ts]
---
## Symptom

The first write into a space after its database opened took time in proportion to the space's log: about 6.8 s natively at 81,000 changes, about 1.8 s in a browser tab at 10,000 changes and an estimated 14 s in a tab at 81,000, one record to a change. The writes after it ran at the usual rate.

## When

On every device, natively and in the browser, at the first write into a space after the database opened. It mattered most for long logs of small changes.

## Cause

To learn the heads and the highest clock that the next change takes, the first write opens every change of the log once. For each change it ran a lookup of its own in the local log table, and decoded every operation of the payload, though it needs only the payload's clock and dependencies.

## Fix

The first write reads the log table in one scan, and reads of each payload its clock and its dependencies without decoding its operations. At 81,000 changes it takes about 6 s natively instead of 6.8 s; in a tab at 10,000 changes, 1.5 s instead of 1.8 s. Each change's signature is still checked and its payload still decrypted. Nothing on disk or on the wire changes.
