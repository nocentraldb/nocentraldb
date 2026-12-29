---
type: fix
tickets: [NOC-1060]
introduced: 0.4.0
components: [sdk-ts]
---
## Symptom
After an app closed a database that had posted a pairing request, the database kept syncing in the background for up to 10 minutes, and opening the same database again in that time synced it a second time beside the first.

## When
In a Tauri app, or another app on the native bridge, that opens a database to request pairing (`account.requestPairing` or `waitForPairing`), closes it before the request is answered, declined or withdrawn, and opens the same database again.

## Cause
The wait for the request's completion held the database open after `close()`, until the request lapsed.

## Fix
`close()` now ends the database's pairing calls that wait for the other side, the wait for a challenge and the wait for an answer, and lets go of the requests it posted, so the database closes and stops syncing at once. A call that already acts finishes first: an answer the new device received completes its pairing, and an accept or a pairing with one scan runs to its end, so a new device that holds its answer is added to its spaces. A request that was not withdrawn stays open at the relay until it lapses, as before, and a call that the close ended never settles, as no pairing call settled after a close before.
