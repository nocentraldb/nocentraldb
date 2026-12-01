# 2026-12-01 · NOC-729 · The PGP word list is committed under docs/rfc/vectors/0019 with its SHA-256, and the core embeds a byte-identical copy that a test compares

- Decided by: coding agent (NOC-729)
- Why: RFC 0019 commits the list "beside the RFC's vectors with its SHA-256" (`pgp-word-list.txt` and `pgp-word-list.txt.sha256`), but a published crate cannot `include_str!` a file outside its own directory, so `ncdb-core` keeps `src/fingerprint_words/pgp-word-list.txt`, and `tests/fingerprint_words.rs` checks that it equals the committed file and its SHA-256. The TypeScript SDK reads the words from the core through the bridge and embeds no list of its own, so both SDKs show the same 512 words from one copy.
- Instead of: the list only in the crate, as the BIP-39 list is, which leaves nothing beside the vectors; or a second copy in the TypeScript package, which would be one more list to keep equal.
- Topics: fingerprint, pairing, core, rfc-0019
