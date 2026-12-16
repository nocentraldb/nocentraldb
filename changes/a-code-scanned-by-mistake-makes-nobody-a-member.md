---
type: fix
tickets: [NOC-927]
introduced: cycle
components: [core, sdk-rust, sdk-ts]
---
## Symptom
`db.account.pairThroughRelay` failed with `pairingExpired` but had already added the scanned device to every space the account administers.

## When
The person scanned a QR code of a device that waits for no answer from this account, such as another person's device or an old screen.

## Cause
The SDK added the device to the spaces before it sent the answer, and only the relay knows whether the device waits.

## Fix
The SDK sends the answer first and adds the device to the spaces only once the relay took it. A refused answer adds nobody. An add that fails after that is tried again inside the call. If it still fails, the call fails with that add's error, and `db.account.pair` with the same invitation adds the device to the spaces it is still missing from.
