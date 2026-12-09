---
type: fix
tickets: [NOC-837]
introduced: 0.1.0
components: [core, sdk-rust, sdk-ts]
---
## Symptom

After its database opened, a space kept about 52 bytes for every change in its log until the first write into it: 4.2 MB natively at 81,000 changes and about 0.5 MiB in a browser tab at 10,000 changes, one record to a change.

## When

On every device, natively and in the browser, from the open of a database until the first write into each of its spaces. It mattered most for long logs of small changes.

## Cause

The next change takes the heads and the highest clock from the log. For each change the device folded, the core kept its id in a set of changes still to be read, though the first write reads every folded change in one pass anyway.

## Fix

Until that pass, the core keeps only the fact that the pass is due, not every change's id. After an open, a space holds 21.7 MB natively at 81,000 changes instead of 25.9 MB. The first write reads the same changes and finds the same heads and clock as before. Nothing on disk or on the wire changes.
