# 2026-12-01 · NOC-732 · Opening a sealed request or answer refuses one whose length field points past the padded plaintext or whose padding holds a byte that is not zero

- Decided by: coding agent, NOC-732
- Why: RFC 0019 pads with zero bytes. Reading only the length would accept plaintexts the SDK never writes, and give two byte strings the same meaning.
- Instead of: reading the length field and ignoring the padding.
- Topics: core, pairing
