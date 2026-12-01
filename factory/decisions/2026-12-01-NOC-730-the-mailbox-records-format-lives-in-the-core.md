# 2026-12-01 · NOC-730 · The mailbox record's format and its check live in `ncdb_core::mailbox`, which the relay and the SDKs share

- Decided by: coding agent, NOC-730, agreed by pm; part of what the owner decides on NOC-738
- Why: The owner's decision is pending on NOC-738, which recommends this choice. The relay checks a record when a device follows, and the SDK must build it and check it the same way (RFC 0019, "The mailbox key"). One implementation in the core keeps them byte for byte the same. The module holds only what the relay needs to check a record: decode, encode, the signed digest and verify, and the two sealed sizes, 317 and 398. Signing a record, the mailbox key's derivation and the two seals come with the SDK's tickets.
- Instead of: a check of its own in the relay crate, which the SDK ticket would have to write a second time.
- Topics: core, pairing, relay
