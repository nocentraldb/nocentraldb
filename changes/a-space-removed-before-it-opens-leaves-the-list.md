---
type: fix
tickets: [NOC-706]
introduced: cycle
components: [sdk-rust, sdk-ts]
---
## Symptom
A space that `db.spaces.list()` and `db.spaces.subscribe()` listed as joining stayed listed as joining for good when the member was removed before the space opened on the device.

## When
A member is added to a space and removed again before its device first syncs the space.

## Cause
The list kept every space the device had heard of while it held no key for it, even after the relay answered `not_member` or `removed_member`, or the copy folded the member's removal.

## Fix
Such a space now leaves the list, and `db.spaces.subscribe()` reports the new list. A space removed after it opened stays listed with no role, as before.
