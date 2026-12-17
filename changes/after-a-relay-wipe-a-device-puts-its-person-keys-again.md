---
type: fix
tickets: [NOC-841]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom

After a relay was emptied, a device that joined a space afterwards, or reopened with an empty database, could not read the personal fields written before the loss: they stayed unreadable to it for good.

## When

When a relay loses its data, emptied or restored from a backup, and personal fields were written before the loss, or between the restore point and the loss.

## Cause

A device puts the person keys of the fields it writes to the relay once, wrapped so the relay cannot read them, and noted them as done once the relay took them. Nothing put them again after the relay lost them, so a device that came later could not get them.

## Fix

When the relay's epoch changes, which it does after any loss, each device puts the person keys it wrote again, the newest of each person, as it does for a new one. Nothing on disk or on the wire changes.
