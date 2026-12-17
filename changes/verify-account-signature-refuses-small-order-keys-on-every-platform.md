---
type: fix
tickets: [NOC-937]
introduced: 0.5.0
components: [sdk-ts]
---
## Symptom
`nc.verifyAccountSignature` could answer a number for a signature under an identity, or an account key, that is a small-order point, where the Rust SDK and RFC 0003's vector `small-order-keys` answer `null`.

## When
On a platform whose Web Crypto accepts Ed25519 signatures under small-order keys, such as Node 22. No real account has such a key, but an app that takes an identity it has not seen before would have accepted a signature anyone can make.

## Cause
The TypeScript SDK left the check of the key to the platform's Web Crypto, whose answer for a small-order key differs by platform.

## Fix
The SDK refuses a recovery key or an account key that encodes one of the eight small-order points itself, in every encoding the Rust SDK refuses, before it calls Web Crypto. Both SDKs now answer the same on every platform.
