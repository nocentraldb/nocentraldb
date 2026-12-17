# 2026-12-13 · NOC-934 · Neither the account's device's nor the new device's pairing request object gives the fingerprint or its words

- Decided by: pm, 2026-12-13, NOC-934, under the owner's guidelines (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: `fingerprint` and `fingerprintWords` leave the incoming request on the account's device (`IncomingPairing`), since an app that shows them there lets the person copy the words from the same screen, and leave the new device's `PairingRequest`, which then shows only the two words, as NOC-923 describes. It is built API, so it is a breaking change before 1.0.
- Instead of: keeping `fingerprint` and `fingerprintWords` on `IncomingPairing` and `PairingRequest`, which lets the person copy the words from the same screen.
- Topics: rfc-0019, rfc-0010, pairing
