---
type: fix
tickets: [NOC-1021]
introduced: 0.1.0
components: [sdk-rust]
---
## Symptom
A device that was added to a space did not sync it until something else happened on the connection: the next live change, a local write, or the idle ping five minutes later.

## When
The relay told the device about the new space while the device was waiting for another answer from the relay, as it does while it syncs its other spaces, which is common under load.

## Cause
The sync loop had already taken its list of spaces for that round, so the new space was left out of it, and the loop then waited for the next message.

## Fix
When the relay adds the device to a space during a round, the loop runs the round again before it waits, so the space syncs at once.
