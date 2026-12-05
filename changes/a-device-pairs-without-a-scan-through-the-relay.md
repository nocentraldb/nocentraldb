---
type: feature
tickets: [NOC-732]
components: [core, sdk-rust, sdk-ts]
---
## Problem
Pairing a new device took two codes carried between the devices: two scans, or two texts copied by hand. A device that cannot be scanned had no way to ask the account for a pairing on its own.

## Use
The new device, opened for pairing with a relay, asks the account whose identity the app gives it, and shows its fingerprint. A device of the account follows the requests, asks the person for two of the new device's fingerprint words, and accepts or declines.

```ts
// On the new device:
const request = await db.account.requestPairing({ identity });
show(request.fingerprintWords, request.fingerprint);
const { notices } = await request.completed;

// On a device of the account:
const stop = db.account.pairingRequests().subscribe((requests) => show(requests));
const [first, second] = chosen.challenge();
const { added, askAdmins } = await chosen.accept([ask(first), ask(second)]);
```

In Rust: `db.account().request_pairing(&identity)` and `db.account().pairing_requests()`, whose `IncomingPairing` has `challenge()`, `accept(answers)` and `decline()`. A request lives 10 minutes; the new errors are `pairingDeclined`, `pairingExpired` and `unknownMailbox`. The relay must serve the account's pairing mailbox (RFC 0019); the AWS relay does not yet.
