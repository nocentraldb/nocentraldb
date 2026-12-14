---
type: fix
tickets: [NOC-977]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom
`members.add` accepted an invitation whose certificate was under an account key that its account had replaced, when the device knew the newer account key from another space but not from the space it added to.

## When
An admin adds a device of another person's account to a space, after that account removed a lost device and renewed its account key, and the admin's device learnt the newer key only in a different space it shares with that account.

## Cause
The add compared the certificate only with the account key statements of the space it added to and with the device's own account's statement.

## Fix
The add compares the certificate with every account key statement the device holds, in any of its spaces and for its own account, and refuses one under a replaced key with `invalidCertificate`, as it already did when the space itself held the newer statement.
