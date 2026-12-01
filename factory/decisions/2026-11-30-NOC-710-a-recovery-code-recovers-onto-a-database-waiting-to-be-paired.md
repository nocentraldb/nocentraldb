# 2026-11-30 · NOC-710 · A recovery code recovers onto a database that waits to be paired, and a database that holds an account refuses it

- Decided by: Carsten, 2026-11-30, on NOC-710 (option 1)
- Why: a database waiting to be paired holds no account, no account key and no space, so nothing is lost when the SDK drops the member key it drew for the pairing, recovers the account onto that database and writes origin `recovered`; the person's one step, "use the recovery code instead", stays one call under the same name. A pairing answer that arrives later for the dropped member key fails with `invalidCertificate`, and the pairing request at the relay (RFC 0019) expires unused. A database that holds an account still fails with `invalidValue` and stays untouched, as NOC-267 decided, so a recovery code never replaces an account's keys without a word.
- Instead of: deleting the waiting database first with NOC-531's delete (option 2), which waits for that call and makes two calls of one step; recovering under a second name (option 3), which leaves the waiting database in storage for good.
- Topics: rfc-0010, rfc-0009, accounts, recovery, pairing, sdk-rust, sdk-ts
- Supersedes: 2026-11-13-NOC-267-recovery-does-not-open-a-database-that-exists.md
