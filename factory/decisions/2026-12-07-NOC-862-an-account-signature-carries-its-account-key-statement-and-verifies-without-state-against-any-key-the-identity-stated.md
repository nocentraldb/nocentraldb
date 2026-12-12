# 2026-12-07 · NOC-862 · An account signature carries its account key statement and verifies without state, against any account key the identity stated

- Decided by: proposed by the coding agent (NOC-862); the owner decides with the review of the RFC's pull request
- Why: the identity is the recovery key, and the account key that signs changes when a lost device is answered, so the signature is a canonical CBOR map of the account key statement (key 1) and the 64-byte Ed25519 signature (key 2). A verifier checks the statement against the identity, then the signature against the account key the statement names, both with strict Ed25519 (small-order keys and points, non-canonical S and encodings fail). It keeps no state, so it accepts an older account key too; RFC 0003 says so plainly, and the verifier answers the statement's number, so an app can refuse an older key itself (NOC-868).
- Instead of: a bare 64-byte signature, which a verifier who knows only the identity cannot check; and refusing older statements, which needs state the verifier does not have.
- Topics: rfc-0003, format, crypto, accounts
