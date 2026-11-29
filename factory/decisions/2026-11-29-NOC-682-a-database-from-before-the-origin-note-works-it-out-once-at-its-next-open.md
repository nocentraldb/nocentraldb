# 2026-11-29 · NOC-682 · A database from before the table `origin` works its origin out once, at its next open: paired with a `joined` row or an account space another member created, created otherwise

- Decided by: Carsten, 2026-11-29, on NOC-682 (Q1, A)
- Why: nothing on disk tells the three origins apart for sure, and the copy shows a pairing in two ways: the `joined` row a paired device keeps until the account space arrives, and an account space whose genesis creator is another member. The SDK reads both before it deletes the row on that open, writes the note, and reads the note from then on. It is wrong where the copy does not show it, and RFC 0010 names those cases: a device recovered before the table, a paired device that holds neither the row nor the account space, an agent paired before it, and a linked database whose person's account space has not arrived.
- Instead of: always `created` (B), which is wrong for every old paired device; a fourth value, `unknown` or `null` (C), which changes the union of NOC-586.
- Topics: rfc-0010, accounts, pairing, migration, sdk-rust
