---
type: feature
tickets: [NOC-729]
components: [core, sdk-rust, sdk-ts]
---
## Problem
A person who pairs a device compares its fingerprint on both screens, and the SDKs showed it only as 60 digits in twelve blocks of five, which are slow to compare and easy to skim.

## Use
Show the same fingerprint as 32 words of the PGP word list, one per byte of its full digest, in eight blocks of four (RFC 0019, "R2. The fingerprint as words"). On the new device, the invitation carries both forms; on the device of the account, ask for the words of the invitation it reads:

```ts
const own = await db.invitation();
show(own.fingerprintWords, own.fingerprint); // on the new device

const invitation = nc.invitation(text); // on the device of the account
const words = await db.account.pairingFingerprintWords(invitation);
// "hockey Eskimo playhouse examine …": compared by a person, then
await db.account.pair({ kind: "device", invitation });
```

In Rust, `invitation.fingerprint().words()` returns the 32 words as `[&'static str; 32]`, and `Display` keeps the digits. The words are not a shorter code: they show all 256 bits of the digest, and `members.add` still takes the digits.
