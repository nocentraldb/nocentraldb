# 2026-12-14 · NOC-979 · The account's devices follow each other into every space one of them administers, for the account's whole life

- Decided by: pm, 2026-12-14, NOC-979
- Why: RFC 0010 added a new device to the account's spaces only at pairing, so a space a device created later, or one someone shared with it later, never reached the account's other devices (nexflow.it NEX-568). Now, whenever a device of the account is an admin of an app space and another device of the account was never a member of it, the admin device's SDK adds the other one as an admin, the role the account's devices hold there. This happens when the device creates the space, after a sync adds it to one, at open, and for a space a pairing missed. The other device's certificate comes from the account space's membership, so no invitation and no fingerprint check is needed. Agents are no members of the account space and join nothing automatically.
- Instead of: adding devices only at pairing, which leaves each later space to the app; or other admins' SDKs admitting a certified device of a known account on their own, which RFC 0008 never allows.
- Topics: rfc-0010, accounts, membership, pairing
