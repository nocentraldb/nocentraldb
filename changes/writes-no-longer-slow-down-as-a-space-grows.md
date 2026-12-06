---
type: fix
tickets: [NOC-819]
introduced: 0.1.0
components: [core, sdk-rust, sdk-ts]
---
## Symptom

Writing to a space that syncs got slower as the space's log grew. In a browser tab, one-record writes ran at about 90 per second at the start and about 5 per second near 75,000 changes. Natively, the relay fell further and further behind the writes: 10,000 one-record writes took 21 s to reach the relay, 200,000 took 3,343 s.

## When

When a device writes to a space with a long log while it syncs, one change at a time or in a burst, natively and above all in a browser tab.

## Cause

Every push looked through every change of the space in the log to find the few the relay had not confirmed yet, so each push cost more as the log grew. In a tab, the push shares one thread with the writes, so each write waited for it.

## Fix

A push now reads only the changes that came since the last push, and finds where it ends without reading the space's log. A one-record write costs the same at 100,000 changes as at 1,000: natively, 100,000 one-record writes ran at about 600 per second at the start and about 470 per second at the end, and reached the relay in 288 s. Nothing on disk or on the wire changes.
