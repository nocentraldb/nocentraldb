# 2026-12-05 · NOC-790 · A stored file is sealed in 64 KiB chunks, each with XChaCha20-Poly1305, a random nonce, and its index and a last-chunk flag in the associated data

- Decided by: Carsten, 2026-12-05, NOC-790 (option 1, comment 859616e3)
- Why: No member, the browser included, needs the whole file in memory to seal, check or open it, a download is checked as it arrives and resumes after the last chunk that verified, and the index and last flag keep chunks from being reordered or cut off (the STREAM construction, as age uses it).
- Instead of: Libsodium's secretstream, which would add libsodium or a port of it beside the RustCrypto crates; one AEAD over the whole file, which needs it all in memory.
- Topics: rfc-0022, files, crypto, format
