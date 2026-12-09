# 2026-12-09 · NOC-816 · A recovered device reads a backed-up space only, shows it as `restored` with no role, and writes there once an admin adds it

- Decided by: Carsten, 2026-12-09, NOC-816 Q6 ("Dann stimme ich allen Empfehlungen zu.")
- Why: as recommended on NOC-816: with the code it fetches and opens its backups, and the relay serves it pull, keys, person-keys and subscribe for those spaces, never push. It is not a member, so other members do not see it. A restored space shows in `db.spaces` with no role and the status `restored`; a write there fails with `notAllowed`. An admin adds the device to write, as today, and the SDK lists those spaces; where no other admin exists the space stays read-only and the app copies its data into a new space.
- Instead of: a device of the same account adding itself back with the account's role, which would make a certificate grant a right, which RFC 0010 rules out, and would change RFC 0008.
- Topics: rfc-0010, rfc-0007, rfc-0009, membership, recovery, public-api
