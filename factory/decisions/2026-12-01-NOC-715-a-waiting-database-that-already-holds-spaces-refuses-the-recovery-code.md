# 2026-12-01 · NOC-715 · A database waiting to be paired that already holds spaces refuses the recovery code

- Decided by: Carsten, 2026-12-01, on NOC-715 (option A)
- Why: such a database exists only when a device of the account ran `pair` and the answer never arrived, so its member key is already a member of the account's spaces. Recovering would drop that key and leave it in those spaces' member lists, run by nobody. Refusing with `invalidValue` loses nothing and keeps the database as it was; the person completes the pairing or recovers onto a new database. This covers the case the NOC-710 decision of 2026-11-30 did not name, and leaves that decision as it stands for a waiting database that holds no space.
- Instead of: dropping the spaces from the view and recovering anyway (option B), which keeps the person's one step one call but leaves a dead member in every space of the account until an admin removes it.
- Topics: rfc-0010, accounts, recovery, pairing, sdk-rust, sdk-ts, rfc-0009
