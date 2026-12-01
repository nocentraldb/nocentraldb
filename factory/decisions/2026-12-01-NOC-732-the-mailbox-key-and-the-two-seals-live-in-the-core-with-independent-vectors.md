# 2026-12-01 · NOC-732 · The mailbox key's derivation, signing the mailbox record and the two seals live in `ncdb_core::mailbox`, with vectors under docs/rfc/vectors/0019 that mailbox.py writes with its own HKDF, HPKE and CBOR

- Decided by: coding agent, NOC-732
- Why: Both SDKs run the core, natively and in the browser, so one implementation keeps them the same byte for byte, beside the record check the relay already shares (NOC-730). An independent script, as for RFC 0010's pairing answer, catches a mistake both sides of one implementation would share.
- Instead of: a seal in each SDK, or vectors the core writes itself.
- Topics: core, pairing, vectors
