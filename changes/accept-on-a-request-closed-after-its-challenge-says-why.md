---
type: fix
tickets: [NOC-1047]
introduced: cycle
components: [sdk-rust, sdk-ts]
---
## Symptom

`IncomingPairing::accept` (`accept` in the TypeScript SDK) on a request that closed after `challenge()` failed with `NotAllowed` and "accept needs the positions of challenge(), which has not resolved for this request yet", instead of `PairingExpired` with the reason the request closed.

## When

When the request closes between `challenge()` and `accept`, for example because the requesting side withdraws while the person types the words.

## Cause

`accept` looked for the kept challenge before it checked that the request was still open, and closing a request forgets its challenge, so a closed request looked unchallenged.

## Fix

`accept` checks first that the request is still open, as `challenge()` and `decline()` do, so a closed request fails with `PairingExpired` and its reason, such as `withdrawn`. Nothing on disk or on the wire changes.
