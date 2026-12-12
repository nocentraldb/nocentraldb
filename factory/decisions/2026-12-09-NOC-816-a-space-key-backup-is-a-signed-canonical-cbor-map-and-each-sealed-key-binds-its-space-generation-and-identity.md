# 2026-12-09 · NOC-816 · A space-key backup is a canonical CBOR map signed under "nocentraldb/space-backup", and each sealed key's `info` binds its space, generation and identity

- Decided by: Carsten, 2026-12-09, NOC-816 Q7 ("Dann stimme ich allen Empfehlungen zu.")
- Why: as recommended on NOC-816: keys 1 space id, 2 identity, 3 keys (one {1 generation id, 2 sealed key} per head), 4 writer, 5 signature by the writer's member signing key over H("nocentraldb/space-backup" || canonical map of keys 1 to 4); each sealed key uses info = "nocentraldb/space-backup" || space id || generation id (8 bytes, big-endian) || identity. It follows RFC 0003's rule for signed inputs, a context string of its own and a canonical map, and binds each sealed key as the key envelope's `info` binds space, generation and recipient.
- Instead of: an unsigned backup, which the relay could not check; one backup item per head.
- Topics: rfc-0010, rfc-0007, format, crypto
