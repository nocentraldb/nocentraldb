---
type: fix
tickets: [NOC-1070]
introduced: 0.4.0
components: [sdk-ts]
---
## Symptom
In a browser, a pairing call that waited for the relay could stay pending for good when another tab took the database over, or settle with the result of a later pairing call.

## When
An app open in several tabs of one browser, where the tab that holds the database closes or is reloaded while a pairing call waits: `requestPairing`, `waitForPairing`, `pairThroughRelay`, a request's `challenged`, `completed` or `withdraw`, or an incoming request's `challenge`, `accept` or `decline`.

## Cause
The SDK matched each waiting call to its result by a number the core gave it, and the core that takes over counts from 1 again, holding none of the old core's requests.

## Fix
A takeover now settles every pairing call that waited, and no result of the old core reaches a call. A call that no tab ran yet runs once, in the tab that takes over, and settles with its result. `requestPairing`, `waitForPairing` and `decline` that waited are sent again, once, since the relay replaces an open request and refuses a decline of a closed one; lost to a further takeover, they fail with `unavailable`. `pairThroughRelay`, `challenge` and `accept` that waited fail with `unavailable`, and with `storageFailed` when the tab that ran them closed before it answered; they are not sent twice, and the app reads the account's devices, or the pairing requests, before it tries again. A request or wait posted before the takeover settles from the account the new core names: if the database is now paired to that account, `completed` resolves with no notices and `challenged` and `withdraw` fail with `pairingExpired`, reason `"answered"`; otherwise all three fail with `pairingExpired`, reason `"lapsed"`. A followed `pairingRequests()` is followed again, and `db.account.identity` and `origin` follow the new core. In a tab that follows the owner, and in one whose open waited for another tab, `db.account.origin` now reads the account's origin instead of null.
