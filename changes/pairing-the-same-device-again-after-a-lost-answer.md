---
type: fix
tickets: [NOC-908]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom
When a pairing's answer never reached the new device, every later pairing with the same invitation failed with `alreadyMember`. The new device stayed a member of the account's spaces without being paired, and the only way out was to delete its database.

## When
The relay connection dropped while a device of the account accepted the pairing, the new device restarted while its request was open, or the pairing failed at one of the account's spaces after it had added the new device to earlier ones.

## Cause
`db.account.pair` (Rust `Account::pair`) adds the new device to the account's spaces before it returns the answer, and refused a second pairing as soon as the device was a member of one of them.

## Fix
Pairing the same invitation again counts each space where the device already is a member under this account's certificate as done, adds it to the spaces it is still missing from, and returns a fresh answer that completes the pairing. A device that another account certified is still refused with `alreadyMember`, now before it is added to any space.
