---
type: feature
tickets: [NOC-733]
components: [core, sdk-rust, sdk-ts]
---
## Problem
Pairing a new device with the two codes took two scans: the account's device scanned the new device's invitation, and the new device then had to read the answer back from the account's device. Where only one of them has a camera, the answer was copied by hand.

## Use
The new device, opened for pairing with a relay, waits for an answer from the account whose identity the app gives it, and shows its invitation as a QR code. A device of the account scans it and pairs it; the answer comes back through the relay, sealed to the new device.

```ts
// On the new device:
const invitation = await db.invitation();
const wait = await db.account.waitForPairing({ identity });
showQrCode(invitation.toString());
const { notices } = await wait.completed;

// On a device of the account, after the person scanned the code:
const { added, askAdmins } = await db.account.pairThroughRelay({ kind: "device", invitation: scanned });
```

In Rust: `db.account().wait_for_pairing(&identity)`, whose `PairingWait` has `until()`, `completed()` and `withdraw()`, and `db.account().pair_through_relay(PairKind::Device, &invitation)`. A wait lives 10 minutes. The new device takes an answer only from the account the app named. The relay must serve the account's pairing mailbox (RFC 0019); the AWS relay does not yet.
