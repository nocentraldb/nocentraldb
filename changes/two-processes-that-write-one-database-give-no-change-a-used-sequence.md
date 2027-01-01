---
type: fix
tickets: [NOC-1080]
introduced: 0.1.0
components: [core, sdk-rust]
---
## Symptom
When two handles of one native database wrote, in one process or in two, such as a desktop app and a command-line tool of the same member, the member was later reported as equivocating: `space.status().equivocations` named two of its changes, on this device after it opened again and on every other member after sync. Nothing was lost or rejected. A space that one handle created or joined was not found by the other handle until it opened again.

## When
A handle wrote after another handle of the same database had written since the first one opened.

## Cause
A handle takes the member's next author sequence, the changes it depends on and the highest clock from the log it loaded when it opened. It did not see what another handle committed after that, so its next change took a sequence the other handle had already used.

## Fix
A write takes the database's write lock first and reads what another handle committed since it last looked, together with each space's membership and keys. Only then does it check the member's role, take the next sequence and seal, so it writes after the other handle's changes, under the current key. It commits before it answers. A space the other handle created or joined can be read and written at once. Without a second handle, a write reads only SQLite's data version.

A write is now stored whole or not at all: when any of it fails, the person key it drew for a new person is not kept either.
