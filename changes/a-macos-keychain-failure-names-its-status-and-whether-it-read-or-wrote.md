---
type: fix
tickets: [NOC-1081]
introduced: 0.1.0
components: [sdk-rust]
---
## Symptom
On macOS, when the keychain failed in a way the SDK does not count as a refusal, opening a database failed with `keyStoreUnavailable` and the message said only that "the platform failed". Neither the person nor we could tell what had failed.

## When
A read, write or removal of the database's entry in the macOS keychain failed with a status other than a denied or cancelled prompt, for example `CSSMERR_CSP_INTERNAL_ERROR` on a read.

## Cause
The keystore kept only the kind of the failure and dropped the keychain's status code.

## Fix
The message now names the keychain's status code and whether the entry was being read, written or removed, for example "the keychain failed reading the entry, with status -2147416063". It holds nothing else of the failure, and never the entry's secret. Other platforms, and a keystore that cannot be opened at all, keep the message they had.
