---
type: fix
tickets: [NOC-818]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom

After a relay lost a space's data, a device's changes could stay refused for good: they showed in `space.status.refused` and never reached the other devices, even once the space was back at the relay. Only a fresh database got out of it.

## When

When a relay is emptied or restored from a backup, and a device that did not create a space reconnects and pushes it before the space's creator has pushed it again.

## Cause

Only the space's creator may push the space's first change again. Until it does, the relay refuses the other devices' pushes with `not_member` and `unknown_space`, and the SDK kept those refusals for good, as it does for a change the relay finds bad.

## Fix

These two codes say that the space, or the device's membership in it, is missing at the relay, not that the change is bad. The SDK now pushes those changes again once the relay lists the space for the device again, or its epoch changes. A refusal for any other reason stays. Nothing on disk or on the wire changes.
