# 2026-12-01 · NOC-730 · The mailbox record's format, signature and check live in `ncdb_core::mailbox`, which the relay and the SDKs share

- Decided by: coding agent, NOC-730
- Why: the relay checks a record when a device follows, and the SDK must build it and check it the same way (RFC 0019, "The mailbox key"). One implementation in the core keeps them byte for byte the same. The module holds the record (decode, encode, sign, verify) and the two sealed sizes, 317 and 398. The mailbox key's derivation and the two seals are not built yet.
- Instead of: a check of its own in the relay crate, which the SDK ticket would have to write a second time.
- Topics: core, pairing, relay
