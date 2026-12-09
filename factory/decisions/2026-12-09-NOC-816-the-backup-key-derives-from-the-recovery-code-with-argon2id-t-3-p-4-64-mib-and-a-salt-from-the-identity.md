# 2026-12-09 · NOC-816 · The backup key derives from the recovery code with Argon2id (t=3, p=4, 64 MiB) and a salt from the identity, then HKDF to its seed

- Decided by: Carsten, 2026-12-09, NOC-816 Q1 ("Dann stimme ich allen Empfehlungen zu.")
- Why: as recommended on NOC-816: Argon2id (RFC 9106) on the code's 128 bits with RFC 9106's second setting, t=3, p=4, m=64 MiB, the one for devices with little memory, so it runs on a phone and in a browser's WASM; the salt is the first 16 bytes of SHA-256("nocentraldb/space-backup-salt" || identity), so every device derives it and nothing is stored; HKDF ("nocentraldb/space-backup-key") turns the 32-byte output into the backup key pair's seed. The code's 128 random bits are what protect the backups; Argon2id adds a constant factor. The RustCrypto `argon2` crate, which has no audit we know of, is accepted with this.
- Instead of: m=2 GiB, t=1 (RFC 9106's first setting), too much memory for phones and browsers; HKDF alone, against NOC-498's "memory-hard"; a random salt kept at the relay, more state and two devices could race.
- Topics: rfc-0010, crypto, recovery, keys
