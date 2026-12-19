# 2026-12-12 · NOC-896 · RFC 0003 gains the space-key backup's derivation, signed map, primitives and hybrid seal as RFC 0010 gives them

- Decided by: pm, 2026-12-12, NOC-896, carrying out the owner's decisions on NOC-816 (Carsten, 2026-12-09) and NOC-904 (Carsten, 2026-12-11)
- Why: the derivation and the seal are formats of keys, which belong in RFC 0003, while NOC-501 wrote them into RFC 0010 and listed RFC 0003's change as its follow-up. RFC 0003 takes them as decided, deciding nothing new: the backup secret, seed and key and the backup's signed map with its sealed key, `info` and byte order join "Formats of what keys sign and derive"; Argon2id and HPKE with X-Wing, with their crates and missing audits, join "Primitives"; "Not post-quantum in v1" names the backup's seal as the one hybrid seal, with the key envelopes on the v1 suite. That CI confirms the X-Wing crates' build for wasm32 stays open until the backup is built.
- Instead of: leaving RFC 0010 alone to state formats of keys that RFC 0003 defines for every other key.
- Topics: rfc-0003, crypto, recovery, keys, format
