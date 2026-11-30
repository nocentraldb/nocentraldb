# 2026-11-29 · NOC-588 · A rich-text field nothing was written to reads unset, None in Rust, not as an empty document

- Decided by: Carsten (2026-11-29, NOC-588, a)
- Why: every field nobody wrote reads unset (RFC 0005), so rich text behaves as the other types do.
- Instead of: reading an unwritten field as an empty document.
- Topics: rich-text, rfc-0013, reads, sdk-api
